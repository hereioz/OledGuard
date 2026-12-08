using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows;
using System.Windows.Threading;
using WinForms = System.Windows.Forms;

namespace OledGuard
{
    public enum GuardState { Monitoring, Active, Disabled, Paused, Blocked }

    public partial class App : Application
    {
        const string MutexName = "OledGuard_SingleInstance_7c1e";
        const string ShowEventName = "OledGuard_Show_7c1e";

        Mutex? _mutex;
        EventWaitHandle? _showEvent;
        WinForms.NotifyIcon? _tray;
        WinForms.ToolStripMenuItem? _pauseItem;
        MainWindow? _main;

        readonly DispatcherTimer _timer = new() { Interval = TimeSpan.FromMilliseconds(250) };
        readonly List<SaverWindow> _savers = new();
        DateTime _saverStart;
        uint _baselineTick;
        bool _baselineSet;
        readonly MediaWatcher _media = new();
        DateTime _holdMark = DateTime.MinValue;   // last moment media/fullscreen counted as "someone is watching"

        public AppSettings Settings { get; private set; } = new();
        public TimeSpan Idle { get; private set; }
        public GuardState State { get; private set; }
        public string BlockReason { get; private set; } = "";
        public DateTime? PausedUntil { get; private set; }
        public bool IsExiting { get; private set; }
        bool _screenOff;
        DateTime _lastOffCommand;
        public bool SaverActive => _savers.Count > 0 || _screenOff;
        public bool ScreenOffActive => _screenOff;

        /// <summary>Raised ~4x per second so the UI can refresh.</summary>
        public event Action? StateChanged;

        protected override void OnStartup(StartupEventArgs e)
        {
            base.OnStartup(e);

            // Utility: dump the logo as a .ico (used to brand the exe).
            int iconArg = Array.IndexOf(e.Args, "--export-icon");
            if (iconArg >= 0 && iconArg + 1 < e.Args.Length)
            {
                IconFactory.WriteIco(e.Args[iconArg + 1], 16, 24, 32, 48, 64, 128, 256);
                Shutdown();
                return;
            }

            _mutex = new Mutex(true, MutexName, out bool isFirst);
            if (!isFirst && CloseOlderInstances())
            {
                // An outdated copy was running (e.g. an old build); we take over from it.
                try { isFirst = _mutex.WaitOne(TimeSpan.FromSeconds(5)); }
                catch (AbandonedMutexException) { isFirst = true; }
            }
            if (!isFirst)
            {
                // Already running: ask the existing instance to show its window (not for a quiet sign-in start).
                if (!e.Args.Contains("--tray"))
                    try { using var ev = EventWaitHandle.OpenExisting(ShowEventName); ev.Set(); } catch { }
                Shutdown();
                return;
            }

            _showEvent = new EventWaitHandle(false, EventResetMode.AutoReset, ShowEventName);
            new Thread(() =>
            {
                while (_showEvent.WaitOne())
                {
                    if (IsExiting) break;
                    Dispatcher.BeginInvoke(ShowMain);
                }
            }) { IsBackground = true }.Start();

            ShutdownMode = ShutdownMode.OnExplicitShutdown;
            Settings = AppSettings.Load();
            SetupAutostart();
            CreateTray();
            _media.Start();

            _timer.Tick += (_, _) => Tick();
            _timer.Start();

            if (!e.Args.Contains("--tray")) ShowMain();
        }

        /// <summary>Turns "Start with Windows" on at first run, and keeps the registered path pointing at this exe.</summary>
        void SetupAutostart()
        {
            try
            {
                if (!Settings.FirstRunDone)
                {
                    Autostart.Set(true);
                    Settings.FirstRunDone = true;
                    Settings.Save();
                }
                else if (Autostart.IsEnabled())
                {
                    // Point "Start with Windows" at this exe if the registered one is gone or is an older OLED Guard
                    // (an outdated copy must not keep starting at sign-in in place of this one).
                    // Older versions used the Run key, which Windows can skip at sign-in: move it to the task.
                    string? registered = Autostart.RegisteredExe();
                    if (Autostart.UsesRunKey() || !File.Exists(registered) ||
                        ExeVersion(registered) < ExeVersion(Environment.ProcessPath))
                        Autostart.Set(true);
                }
            }
            catch { /* registry unavailable: the toggle in the UI will report errors */ }

            try { StartMenu.Ensure(); } catch { /* shortcut is a convenience only */ }
        }

        /// <summary>Called when the main window hides itself; explains the tray once.</summary>
        public void OnHiddenToTray()
        {
            if (Settings.TrayNoticeShown || _tray == null) return;
            Settings.TrayNoticeShown = true;
            Settings.Save();
            _tray.ShowBalloonTip(4000, "OLED Guard is still running",
                "It keeps protecting your screen from the tray. Click the icon to open it, or right-click to exit.",
                WinForms.ToolTipIcon.Info);
        }

        /// <summary>Closes any running OLED Guard that is an older version than this one. Returns true if it closed any.</summary>
        static bool CloseOlderInstances()
        {
            Version mine = ExeVersion(Environment.ProcessPath);
            bool closed = false;
            foreach (var p in Process.GetProcessesByName("OledGuard"))
            {
                try
                {
                    if (p.Id == Environment.ProcessId) continue;
                    if (ExeVersion(p.MainModule?.FileName) >= mine) continue;
                    p.Kill();
                    p.WaitForExit(3000);
                    closed = true;
                }
                catch { /* not ours to touch, or already gone */ }
                finally { p.Dispose(); }
            }
            return closed;
        }

        static Version ExeVersion(string? path)
        {
            try
            {
                var info = FileVersionInfo.GetVersionInfo(path!);
                return new Version(info.FileMajorPart, info.FileMinorPart, info.FileBuildPart, info.FilePrivatePart);
            }
            catch { return new Version(0, 0); }
        }

        void CreateTray()
        {
            var menu = new WinForms.ContextMenuStrip { ShowImageMargin = false };
            menu.Items.Add("Open OLED Guard", null, (_, _) => ShowMain());
            menu.Items.Add("Protect now", null, (_, _) => ShowSaver());
            _pauseItem = new WinForms.ToolStripMenuItem("Pause for 1 hour", null, (_, _) => TogglePause());
            menu.Items.Add(_pauseItem);
            menu.Items.Add(new WinForms.ToolStripSeparator());
            menu.Items.Add("Exit", null, (_, _) => ExitApp());
            menu.Opening += (_, _) => _pauseItem.Text = IsPaused ? "Resume protection" : "Pause for 1 hour";

            _tray = new WinForms.NotifyIcon
            {
                Icon = IconFactory.CreateIcon(WinForms.SystemInformation.SmallIconSize.Width * 2),
                Text = "OLED Guard",
                ContextMenuStrip = menu,
                Visible = true
            };
            _tray.MouseClick += (_, a) => { if (a.Button == WinForms.MouseButtons.Left) ShowMain(); };
        }

        public void ShowMain()
        {
            _main ??= new MainWindow();
            _main.Show();
            if (_main.WindowState == WindowState.Minimized) _main.WindowState = WindowState.Normal;
            _main.Activate();
        }

        bool IsPaused => PausedUntil is DateTime until && until > DateTime.Now;

        public void TogglePause()
        {
            PausedUntil = IsPaused ? null : DateTime.Now.AddHours(1);
            Tick();
        }

        void Tick()
        {
            if (PausedUntil is DateTime until && until <= DateTime.Now) PausedUntil = null;

            // Watching a video or playing fullscreen counts as activity: the countdown holds while it lasts
            // and starts over from the full timeout once it stops.
            string? hold = null;
            if (!SaverActive)
            {
                if (Settings.PauseWhileMediaPlays && _media.IsPlaying())
                    hold = "Media is playing. The countdown starts over when it stops.";
                else if (Settings.SkipWhenFullscreen && Native.IsForegroundFullscreen())
                    hold = "A fullscreen app is in front. The countdown starts over when it closes.";
                if (hold != null) _holdMark = DateTime.Now;
            }
            TimeSpan inputIdle = Native.IdleTime(), sinceHold = DateTime.Now - _holdMark;
            Idle = inputIdle < sinceHold ? inputIdle : sinceHold;

            if (SaverActive)
            {
                State = GuardState.Active;
                // Short grace period so the click/keypress that started a preview doesn't instantly dismiss it,
                // then dismiss on any new input anywhere in the system.
                if (_baselineSet || (DateTime.Now - _saverStart).TotalMilliseconds > 1200)
                {
                    uint last = Native.LastInputTick();
                    if (!_baselineSet) { _baselineTick = last; _baselineSet = true; }
                    else if (last != _baselineTick) HideSaver();
                    else if (_screenOff && (DateTime.Now - _lastOffCommand).TotalSeconds > 60)
                    {
                        // Some setups wake the display without user input; keep it off until someone is back.
                        Native.TurnMonitorsOff();
                        _lastOffCommand = DateTime.Now;
                    }
                }
            }
            else if (!Settings.Enabled) State = GuardState.Disabled;
            else if (IsPaused) State = GuardState.Paused;
            else
            {
                if (hold != null)
                {
                    State = GuardState.Blocked;
                    BlockReason = hold;
                }
                else
                {
                    State = GuardState.Monitoring;
                    if (Idle.TotalMinutes >= Settings.IdleMinutes) ShowSaver();
                }
            }

            if (_tray != null)
                _tray.Text = State switch
                {
                    GuardState.Active => _screenOff ? "OLED Guard — screens off" : "OLED Guard — protecting",
                    GuardState.Disabled => "OLED Guard — off",
                    GuardState.Paused => "OLED Guard — paused",
                    GuardState.Blocked => "OLED Guard — on hold (media / fullscreen)",
                    _ => "OLED Guard — monitoring"
                };

            StateChanged?.Invoke();
        }

        public void ShowSaver()
        {
            if (SaverActive) return;

            _saverStart = DateTime.Now;
            _baselineSet = false;

            if (Settings.Mode == SaverMode.ScreenOff)
            {
                _screenOff = true;
                // Wait a moment so the click or key that triggered "Protect now" doesn't wake the screen right back up.
                var delay = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(700) };
                delay.Tick += (_, _) =>
                {
                    delay.Stop();
                    if (!_screenOff) return;
                    _baselineTick = Native.LastInputTick();
                    _baselineSet = true;
                    Native.TurnMonitorsOff();
                    _lastOffCommand = DateTime.Now;
                };
                delay.Start();
                State = GuardState.Active;
                StateChanged?.Invoke();
                return;
            }

            var screens = Settings.AllMonitors ? WinForms.Screen.AllScreens : new[] { WinForms.Screen.PrimaryScreen! };
            foreach (var s in screens)
            {
                var b = s.Bounds;
                var w = new SaverWindow(Settings, new Int32Rect(b.X, b.Y, b.Width, b.Height), s.Primary || screens.Length == 1);
                w.Closed += (_, _) => { if (_savers.Remove(w)) HideSaver(); };
                _savers.Add(w);
                w.Show();
            }
            (_savers.FirstOrDefault(w => w.IsPrimary) ?? _savers.FirstOrDefault())?.Activate();
            State = GuardState.Active;
            StateChanged?.Invoke();
        }

        public void HideSaver()
        {
            _screenOff = false;   // Windows wakes the monitors on input by itself
            var windows = _savers.ToList();
            _savers.Clear();
            foreach (var w in windows) w.Close();
        }

        public void ExitApp()
        {
            IsExiting = true;
            _timer.Stop();
            HideSaver();
            if (_tray != null) { _tray.Visible = false; _tray.Dispose(); }
            _showEvent?.Set();
            Shutdown();
        }

        protected override void OnExit(ExitEventArgs e)
        {
            if (_tray != null) _tray.Visible = false;
            try { _mutex?.ReleaseMutex(); } catch { }
            base.OnExit(e);
        }
    }
}
