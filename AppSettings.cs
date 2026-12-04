using System;
using System.IO;
using System.Text.Json;
using System.Text.Json.Serialization;
using Microsoft.Win32;

namespace OledGuard
{
    public enum SaverMode { Aurora, Spectrum, Video, Blackout, ScreenOff }

    /// <summary>User preferences, stored as JSON in %AppData%\OledGuard\settings.json.</summary>
    public sealed class AppSettings
    {
        public bool Enabled { get; set; } = true;
        public double IdleMinutes { get; set; } = 5;
        public SaverMode Mode { get; set; } = SaverMode.Aurora;
        public string? VideoPath { get; set; }
        public double Brightness { get; set; } = 0.7;
        public bool AllMonitors { get; set; } = true;
        public bool SkipWhenFullscreen { get; set; } = true;
        public bool PauseWhileMediaPlays { get; set; } = true;
        public bool FirstRunDone { get; set; }
        public bool TrayNoticeShown { get; set; }

        static string Dir => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "OledGuard");
        static string FilePath => Path.Combine(Dir, "settings.json");

        static readonly JsonSerializerOptions Options = new()
        {
            WriteIndented = true,
            Converters = { new JsonStringEnumConverter() }
        };

        public static AppSettings Load()
        {
            try
            {
                if (File.Exists(FilePath))
                    return JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(FilePath), Options) ?? new AppSettings();
            }
            catch { /* corrupt file: fall back to defaults */ }
            return new AppSettings();
        }

        public void Save()
        {
            try
            {
                Directory.CreateDirectory(Dir);
                File.WriteAllText(FilePath, JsonSerializer.Serialize(this, Options));
            }
            catch { /* non-fatal */ }
        }
    }

    /// <summary>"Start with Windows" via the per-user Run key.</summary>
    public static class Autostart
    {
        const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
        const string ValueName = "OledGuard";

        public static bool IsEnabled()
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunKey);
            return key?.GetValue(ValueName) is string;
        }

        public static void Set(bool enabled)
        {
            using var key = Registry.CurrentUser.CreateSubKey(RunKey);
            if (enabled) key.SetValue(ValueName, $"\"{Environment.ProcessPath}\" --tray");
            else key.DeleteValue(ValueName, false);
        }
    }
}
