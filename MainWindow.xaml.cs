using System;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;

namespace OledGuard
{
    public partial class MainWindow : Window
    {
        static readonly double[] IdleSteps = { 0.5, 1, 2, 3, 5, 10, 15, 20, 30, 45, 60 };

        readonly App _app;
        readonly AppSettings _s;
        bool _loading = true;

        public MainWindow()
        {
            InitializeComponent();
            _app = (App)Application.Current;
            _s = _app.Settings;

            Icon = IconFactory.CreateImage(64);
            LogoImage.Source = IconFactory.CreateImage(64);
            IdleSlider.Maximum = IdleSteps.Length - 1;

            LoadSettings();
            _app.StateChanged += Refresh;
            IsVisibleChanged += (_, _) => Refresh();

            SourceInitialized += (_, _) => Native.StyleWindow(new WindowInteropHelper(this).Handle);
            Closing += (_, e) =>
            {
                if (_app.IsExiting) return;
                e.Cancel = true;   // the close button hides to the tray; "Exit" lives in the tray menu
                HideToTray();
            };
            StateChanged += (_, _) =>
            {
                if (WindowState == WindowState.Minimized) HideToTray();   // taskbar minimize also goes to the tray
            };
        }

        void LoadSettings()
        {
            _loading = true;

            int idx = Array.FindIndex(IdleSteps, v => v >= _s.IdleMinutes - 0.001);
            IdleSlider.Value = idx < 0 ? IdleSteps.Length - 1 : idx;
            BrightnessSlider.Value = Math.Round(_s.Brightness * 100 / 5) * 5;

            EnabledToggle.IsChecked = _s.Enabled;
            AllMonitorsToggle.IsChecked = _s.AllMonitors;
            FullscreenToggle.IsChecked = _s.SkipWhenFullscreen;
            MediaToggle.IsChecked = _s.PauseWhileMediaPlays;
            StartupToggle.IsChecked = Autostart.IsEnabled();

            RadioButton tile = _s.Mode switch
            {
                SaverMode.Spectrum => ModeSpectrum,
                SaverMode.Video => ModeVideo,
                SaverMode.Blackout => ModeBlackout,
                SaverMode.ScreenOff => ModeScreenOff,
                _ => ModeAurora
            };
            tile.IsChecked = true;

            UpdateLabels();
            _loading = false;
        }

        void UpdateLabels()
        {
            IdleValue.Text = FormatMinutes(IdleSteps[(int)Math.Round(IdleSlider.Value)]);
            BrightnessValue.Text = $"{BrightnessSlider.Value:0}%";
            VideoRow.Visibility = _s.Mode == SaverMode.Video ? Visibility.Visible : Visibility.Collapsed;

            bool hasVideo = !string.IsNullOrEmpty(_s.VideoPath) && File.Exists(_s.VideoPath);
            VideoPathText.Text = hasVideo ? Path.GetFileName(_s.VideoPath) : "No video selected — Aurora plays instead";
            VideoPathText.Foreground = (Brush)FindResource(hasVideo ? "TextBrush" : "SubBrush");
            VideoPathText.ToolTip = hasVideo ? _s.VideoPath : null;
        }

        // ---------- live status ----------

        void Refresh()
        {
            if (!IsVisible) return;

            double threshold = _s.IdleMinutes * 60;
            double idle = _app.Idle.TotalSeconds;
            double progress;
            string value, label, title, detail;
            Color dot;

            switch (_app.State)
            {
                case GuardState.Active:
                    progress = 1;
                    value = _app.ScreenOffActive ? "Off" : "On";
                    label = _app.ScreenOffActive ? "screens turned off" : "saver running";
                    title = "Protecting your screen"; detail = "Move the mouse or press any key to return.";
                    dot = Color.FromRgb(0x22, 0xD3, 0xEE);
                    break;
                case GuardState.Disabled:
                    progress = 0; value = "Off"; label = "protection disabled";
                    title = "Protection is off"; detail = "Static content can burn in. Turn protection on when you can.";
                    dot = Color.FromRgb(0x6B, 0x72, 0x80);
                    break;
                case GuardState.Paused:
                    var until = _app.PausedUntil ?? DateTime.Now;
                    progress = 0; value = "Paused"; label = $"resumes in {FormatSeconds((until - DateTime.Now).TotalSeconds)}";
                    title = "Paused"; detail = $"Protection resumes automatically at {until:t}.";
                    dot = Color.FromRgb(0xF5, 0x9E, 0x0B);
                    break;
                case GuardState.Blocked:
                    progress = 0; value = "Hold"; label = "countdown on hold";
                    title = "On hold"; detail = _app.BlockReason;
                    dot = Color.FromRgb(0xF5, 0x9E, 0x0B);
                    break;
                default:
                    progress = Math.Clamp(idle / threshold, 0, 1);
                    value = FormatSeconds(Math.Max(0, threshold - idle)); label = "until protection";
                    title = "Monitoring";
                    detail = idle < 3
                        ? "You're active. The countdown runs while you're away."
                        : $"No input for {FormatSeconds(idle)}.";
                    dot = Color.FromRgb(0x4A, 0xDE, 0x80);
                    break;
            }

            SetRing(progress);
            RingValue.Text = value;
            RingValue.FontSize = value.Length > 5 ? 36 : 46;
            RingLabel.Text = label;
            StatusTitle.Text = title;
            StatusDetail.Text = detail;
            StatusDot.Fill = new SolidColorBrush(dot);
            StatusDotGlow.Fill = StatusDot.Fill;
            PauseButton.Content = _app.State == GuardState.Paused ? "Resume" : "Pause 1 h";
        }

        void SetRing(double progress)
        {
            // Dash lengths are measured in multiples of the stroke thickness.
            double t = ProgressRing.StrokeThickness;
            double diameter = ProgressRing.ActualWidth > 0 ? ProgressRing.ActualWidth : 224;
            double circumference = Math.PI * (diameter - t) / t;
            ProgressRing.Opacity = progress < 0.004 ? 0 : 1;
            ProgressRing.StrokeDashArray = new DoubleCollection { circumference * progress, 1000 };
        }

        static string FormatSeconds(double seconds)
        {
            var ts = TimeSpan.FromSeconds(Math.Ceiling(seconds));
            return ts.TotalHours >= 1 ? $"{(int)ts.TotalHours}:{ts.Minutes:00}:{ts.Seconds:00}" : $"{ts.Minutes}:{ts.Seconds:00}";
        }

        static string FormatMinutes(double minutes) => minutes < 1 ? $"{minutes * 60:0} sec" : $"{minutes:0} min";

        // ---------- handlers ----------

        void IdleSlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
        {
            if (_loading) return;
            _s.IdleMinutes = IdleSteps[(int)Math.Round(IdleSlider.Value)];
            _s.Save();
            UpdateLabels();
        }

        void BrightnessSlider_ValueChanged(object sender, RoutedPropertyChangedEventArgs<double> e)
        {
            if (_loading) return;
            _s.Brightness = BrightnessSlider.Value / 100.0;
            _s.Save();
            UpdateLabels();
        }

        void Toggle_Changed(object sender, RoutedEventArgs e)
        {
            if (_loading) return;
            _s.Enabled = EnabledToggle.IsChecked == true;
            _s.AllMonitors = AllMonitorsToggle.IsChecked == true;
            _s.SkipWhenFullscreen = FullscreenToggle.IsChecked == true;
            _s.PauseWhileMediaPlays = MediaToggle.IsChecked == true;
            _s.Save();

            if (sender == StartupToggle)
            {
                try { Autostart.Set(StartupToggle.IsChecked == true); }
                catch (Exception ex)
                {
                    MessageBox.Show(this, "Couldn't update the startup setting:\n" + ex.Message, "OLED Guard");
                }
            }
            Refresh();
        }

        void Mode_Checked(object sender, RoutedEventArgs e)
        {
            if (_loading || sender is not RadioButton { Tag: string tag }) return;
            _s.Mode = Enum.Parse<SaverMode>(tag);
            _s.Save();
            UpdateLabels();
        }

        void Browse_Click(object sender, RoutedEventArgs e)
        {
            var dlg = new Microsoft.Win32.OpenFileDialog
            {
                Title = "Choose a video to loop",
                Filter = "Videos|*.mp4;*.mkv;*.mov;*.wmv;*.avi;*.webm;*.m4v|All files|*.*"
            };
            if (dlg.ShowDialog(this) == true)
            {
                _s.VideoPath = dlg.FileName;
                _s.Save();
                UpdateLabels();
            }
        }

        void Preview_Click(object sender, RoutedEventArgs e) => _app.ShowSaver();
        void Pause_Click(object sender, RoutedEventArgs e) => _app.TogglePause();
        void Minimize_Click(object sender, RoutedEventArgs e) => HideToTray();

        void HideToTray()
        {
            Hide();
            WindowState = WindowState.Normal;
            _app.OnHiddenToTray();
        }
        void Close_Click(object sender, RoutedEventArgs e) => Close();
    }
}
