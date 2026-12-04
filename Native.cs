using System;
using System.Runtime.InteropServices;
using System.Text;

namespace OledGuard
{
    /// <summary>Win32 interop: idle time, fullscreen detection, window styling.</summary>
    internal static class Native
    {
        [StructLayout(LayoutKind.Sequential)]
        struct LASTINPUTINFO { public uint cbSize; public uint dwTime; }

        [StructLayout(LayoutKind.Sequential)]
        struct RECT { public int Left, Top, Right, Bottom; }

        [StructLayout(LayoutKind.Sequential)]
        struct MONITORINFO { public int cbSize; public RECT rcMonitor; public RECT rcWork; public uint dwFlags; }

        [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LASTINPUTINFO plii);
        [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
        [DllImport("user32.dll")] static extern IntPtr GetShellWindow();
        [DllImport("user32.dll")] static extern IntPtr GetDesktopWindow();
        [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
        [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr hWnd, uint flags);
        [DllImport("user32.dll")] static extern bool GetMonitorInfo(IntPtr hMonitor, ref MONITORINFO info);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hWnd, StringBuilder sb, int max);
        [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr after, int x, int y, int cx, int cy, uint flags);
        [DllImport("user32.dll")] public static extern bool DestroyIcon(IntPtr hIcon);
        [DllImport("powrprof.dll")] static extern uint CallNtPowerInformation(int level, IntPtr inBuf, uint inLen, out uint outBuf, uint outLen);
        [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int value, int size);

        public static readonly IntPtr HWND_TOPMOST = new(-1);
        public const uint SWP_SHOWWINDOW = 0x0040;

        /// <summary>Tick count (ms since boot, 32-bit) of the last keyboard/mouse input, system-wide.</summary>
        public static uint LastInputTick()
        {
            var info = new LASTINPUTINFO { cbSize = (uint)Marshal.SizeOf<LASTINPUTINFO>() };
            GetLastInputInfo(ref info);
            return info.dwTime;
        }

        public static TimeSpan IdleTime()
        {
            uint now = unchecked((uint)Environment.TickCount);
            return TimeSpan.FromMilliseconds(unchecked(now - LastInputTick()));
        }

        /// <summary>True when the foreground window covers its whole monitor (games, fullscreen video).</summary>
        public static bool IsForegroundFullscreen()
        {
            IntPtr h = GetForegroundWindow();
            if (h == IntPtr.Zero || h == GetShellWindow() || h == GetDesktopWindow()) return false;

            var sb = new StringBuilder(256);
            GetClassName(h, sb, sb.Capacity);
            string cls = sb.ToString();
            if (cls is "Progman" or "WorkerW" or "Shell_TrayWnd") return false;

            if (!GetWindowRect(h, out RECT r)) return false;
            var mi = new MONITORINFO { cbSize = Marshal.SizeOf<MONITORINFO>() };
            if (!GetMonitorInfo(MonitorFromWindow(h, 2), ref mi)) return false;

            return r.Left <= mi.rcMonitor.Left && r.Top <= mi.rcMonitor.Top
                && r.Right >= mi.rcMonitor.Right && r.Bottom >= mi.rcMonitor.Bottom;
        }

        /// <summary>True when some app asked Windows to keep the display on (ES_DISPLAY_REQUIRED), e.g. a video player.</summary>
        public static bool IsDisplayRequiredByApp()
        {
            try
            {
                const int SystemExecutionState = 16;
                return CallNtPowerInformation(SystemExecutionState, IntPtr.Zero, 0, out uint state, 4) == 0
                       && (state & 0x2) != 0;
            }
            catch { return false; }
        }

        /// <summary>Windows 11: rounded corners, dark frame, subtle border.</summary>
        public static void StyleWindow(IntPtr hwnd)
        {
            int round = 2; DwmSetWindowAttribute(hwnd, 33, ref round, 4);       // DWMWA_WINDOW_CORNER_PREFERENCE
            int dark = 1; DwmSetWindowAttribute(hwnd, 20, ref dark, 4);         // DWMWA_USE_IMMERSIVE_DARK_MODE
            int border = 0x00302320; DwmSetWindowAttribute(hwnd, 34, ref border, 4); // DWMWA_BORDER_COLOR (#202330)
        }
    }
}
