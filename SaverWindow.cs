using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Shapes;

namespace OledGuard
{
    /// <summary>
    /// A borderless, topmost window covering one monitor. It keeps every pixel moving
    /// (or switched off, in Blackout mode) so nothing static stays on the OLED panel.
    /// </summary>
    public sealed class SaverWindow : Window
    {
        public bool IsPrimary { get; }

        readonly Int32Rect _bounds;
        readonly AppSettings _settings;
        readonly Grid _root = new() { Background = Brushes.Black, ClipToBounds = true };
        readonly Grid _stage = new();
        readonly Stopwatch _clock = Stopwatch.StartNew();
        readonly Random _rng = new();
        Action<double>? _frame;
        MediaElement? _media;

        public SaverWindow(AppSettings settings, Int32Rect bounds, bool primary)
        {
            _settings = settings;
            _bounds = bounds;
            IsPrimary = primary;

            WindowStyle = WindowStyle.None;
            ResizeMode = ResizeMode.NoResize;
            ShowInTaskbar = false;
            Topmost = true;
            Background = Brushes.Black;
            Cursor = Cursors.None;
            WindowStartupLocation = WindowStartupLocation.Manual;
            Left = bounds.X; Top = bounds.Y; Width = bounds.Width; Height = bounds.Height; // corrected in SourceInitialized

            _root.Children.Add(_stage);
            _root.Children.Add(new Rectangle
            {
                Fill = Brushes.Black,
                Opacity = 1 - Math.Clamp(settings.Brightness, 0.15, 1.0),
                IsHitTestVisible = false
            });
            if (primary) _root.Children.Add(BuildHint());
            Content = _root;

            string? video = settings.VideoPath;
            switch (settings.Mode)
            {
                case SaverMode.Spectrum: BuildSpectrum(); break;
                case SaverMode.Blackout: BuildBlackout(); break;
                case SaverMode.Video when !string.IsNullOrEmpty(video) && File.Exists(video): BuildVideo(video!); break;
                default: BuildAurora(); break;
            }

            // Place the window in physical pixels so it covers the monitor exactly, whatever the DPI.
            SourceInitialized += (_, _) =>
            {
                var hwnd = new WindowInteropHelper(this).Handle;
                Native.SetWindowPos(hwnd, Native.HWND_TOPMOST, _bounds.X, _bounds.Y, _bounds.Width, _bounds.Height, Native.SWP_SHOWWINDOW);
            };
            Loaded += (_, _) => CompositionTarget.Rendering += OnRendering;
            Closed += (_, _) =>
            {
                CompositionTarget.Rendering -= OnRendering;
                _media?.Stop();
                _media?.Close();
            };

            // Swallow keys so Alt+F4 etc. don't leak to apps underneath; the App dismisses us on any input.
            PreviewKeyDown += (_, e) => e.Handled = true;
        }

        void OnRendering(object? sender, EventArgs e) => _frame?.Invoke(_clock.Elapsed.TotalSeconds);

        double W => _root.ActualWidth > 0 ? _root.ActualWidth : _bounds.Width;
        double H => _root.ActualHeight > 0 ? _root.ActualHeight : _bounds.Height;

        // ------------------------------------------------------------------ Aurora
        // Large soft color blobs drifting over a slowly shifting background: every pixel keeps changing.
        void BuildAurora()
        {
            _stage.Children.Clear();
            var bg = new SolidColorBrush();
            var canvas = new Canvas { Background = bg };
            _stage.Children.Add(canvas);

            double baseHue = _rng.NextDouble() * 360;
            var blobs = new List<(Ellipse shape, GradientStop inner, GradientStop outer, double phase, double speed, double hue)>();
            for (int i = 0; i < 6; i++)
            {
                var inner = new GradientStop(Colors.Transparent, 0);
                var outer = new GradientStop(Colors.Transparent, 1);
                var brush = new RadialGradientBrush { GradientStops = { inner, outer } };
                var e = new Ellipse { Fill = brush };
                canvas.Children.Add(e);
                blobs.Add((e, inner, outer, _rng.NextDouble() * Math.PI * 2, 0.05 + _rng.NextDouble() * 0.08, baseHue + i * 60));
            }

            _frame = t =>
            {
                double w = W, h = H, size = Math.Max(w, h);
                bg.Color = Hsv(baseHue + t * 3, 0.65, 0.16);
                foreach (var b in blobs)
                {
                    double d = size * (0.65 + 0.25 * Math.Sin(t * b.speed * 1.7 + b.phase));
                    b.shape.Width = b.shape.Height = d;
                    double x = w / 2 + Math.Cos(t * b.speed + b.phase) * w * 0.5 - d / 2;
                    double y = h / 2 + Math.Sin(t * b.speed * 1.3 + b.phase * 2) * h * 0.5 - d / 2;
                    Canvas.SetLeft(b.shape, x);
                    Canvas.SetTop(b.shape, y);
                    var c = Hsv(b.hue + t * 9, 0.85, 1.0);
                    b.inner.Color = Color.FromArgb(190, c.R, c.G, c.B);
                    b.outer.Color = Color.FromArgb(0, c.R, c.G, c.B);
                }
            };
        }

        // ---------------------------------------------------------------- Spectrum
        // A rotating full-saturation gradient that sweeps every pixel through every hue (a "pixel refresh").
        void BuildSpectrum()
        {
            var stops = new GradientStopCollection();
            for (int i = 0; i < 5; i++) stops.Add(new GradientStop(Colors.Black, i / 4.0));
            var brush = new LinearGradientBrush { GradientStops = stops };
            _stage.Children.Add(new Rectangle { Fill = brush });

            _frame = t =>
            {
                double a = t * 0.2;
                brush.StartPoint = new Point(0.5 + 0.5 * Math.Cos(a), 0.5 + 0.5 * Math.Sin(a));
                brush.EndPoint = new Point(0.5 - 0.5 * Math.Cos(a), 0.5 - 0.5 * Math.Sin(a));
                for (int i = 0; i < stops.Count; i++)
                    stops[i].Color = Hsv(t * 25 + i * 75, 1.0, 1.0);
            };
        }

        // ------------------------------------------------------------------- Video
        // Loops the user's clip (muted) and slowly drifts it so even static video frames shift.
        void BuildVideo(string path)
        {
            var shift = new TranslateTransform();
            _media = new MediaElement
            {
                Source = new Uri(path),
                LoadedBehavior = MediaState.Manual,
                UnloadedBehavior = MediaState.Manual,
                Stretch = Stretch.UniformToFill,
                IsMuted = true,
                RenderTransformOrigin = new Point(0.5, 0.5),
                RenderTransform = new TransformGroup { Children = { new ScaleTransform(1.03, 1.03), shift } }
            };
            _media.MediaEnded += (_, _) => { _media.Position = TimeSpan.Zero; _media.Play(); };
            _media.MediaFailed += (_, _) => { _media = null; BuildAurora(); };
            _stage.Children.Add(_media);
            _media.Play();

            _frame = t =>
            {
                shift.X = Math.Sin(t * 0.05) * W * 0.012;
                shift.Y = Math.Cos(t * 0.037) * H * 0.012;
            };
        }

        // ---------------------------------------------------------------- Blackout
        // OLED pixels that are black are fully off, so they can't wear. A dim clock drifts around
        // so no lit pixel stays in one place.
        void BuildBlackout()
        {
            var canvas = new Canvas { Background = Brushes.Black };
            var time = new TextBlock
            {
                FontFamily = new FontFamily("Segoe UI Variable Display, Segoe UI"),
                FontWeight = FontWeights.Light,
                FontSize = 96
            };
            var date = new TextBlock
            {
                FontFamily = new FontFamily("Segoe UI Variable Text, Segoe UI"),
                FontSize = 22,
                Margin = new Thickness(4, 0, 0, 0)
            };
            var panel = new StackPanel { Children = { time, date } };
            canvas.Children.Add(panel);
            _stage.Children.Add(canvas);

            double x = _rng.NextDouble() * 300, y = _rng.NextDouble() * 200;
            double vx = 28, vy = 19, last = 0;
            string shown = "";

            _frame = t =>
            {
                double dt = Math.Min(0.1, t - last); last = t;
                string now = DateTime.Now.ToString("t");
                if (now != shown)
                {
                    shown = now;
                    time.Text = now;
                    date.Text = DateTime.Now.ToString("dddd, d MMMM");
                }

                double pw = panel.ActualWidth, ph = panel.ActualHeight;
                x += vx * dt; y += vy * dt;
                if (x < 0) { x = 0; vx = Math.Abs(vx); }
                if (y < 0) { y = 0; vy = Math.Abs(vy); }
                if (x + pw > W) { x = W - pw; vx = -Math.Abs(vx); }
                if (y + ph > H) { y = H - ph; vy = -Math.Abs(vy); }
                Canvas.SetLeft(panel, x);
                Canvas.SetTop(panel, y);

                var c = Hsv(t * 6, 0.35, 0.42);
                time.Foreground = new SolidColorBrush(c);
                date.Foreground = new SolidColorBrush(Color.FromArgb(160, c.R, c.G, c.B));
            };
        }

        // -------------------------------------------------------------------- misc
        UIElement BuildHint()
        {
            var hint = new Border
            {
                Background = new SolidColorBrush(Color.FromArgb(150, 10, 12, 18)),
                CornerRadius = new CornerRadius(14),
                Padding = new Thickness(18, 10, 18, 10),
                HorizontalAlignment = HorizontalAlignment.Center,
                VerticalAlignment = VerticalAlignment.Bottom,
                Margin = new Thickness(0, 0, 0, 60),
                IsHitTestVisible = false,
                Child = new TextBlock
                {
                    Text = "OLED Guard is protecting your screen · move the mouse or press a key to return",
                    Foreground = new SolidColorBrush(Color.FromArgb(220, 238, 241, 247)),
                    FontFamily = new FontFamily("Segoe UI Variable Text, Segoe UI"),
                    FontSize = 14
                }
            };
            hint.BeginAnimation(OpacityProperty, new DoubleAnimation(1, 0, TimeSpan.FromSeconds(1.2))
            {
                BeginTime = TimeSpan.FromSeconds(3.5)
            });
            return hint;
        }

        static Color Hsv(double h, double s, double v)
        {
            h = ((h % 360) + 360) % 360;
            double c = v * s, x = c * (1 - Math.Abs(h / 60 % 2 - 1)), m = v - c;
            (double r, double g, double b) = h switch
            {
                < 60 => (c, x, 0.0),
                < 120 => (x, c, 0.0),
                < 180 => (0.0, c, x),
                < 240 => (0.0, x, c),
                < 300 => (x, 0.0, c),
                _ => (c, 0.0, x)
            };
            return Color.FromRgb((byte)((r + m) * 255), (byte)((g + m) * 255), (byte)((b + m) * 255));
        }
    }
}
