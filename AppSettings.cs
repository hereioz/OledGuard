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

        /// <summary>
        /// Reads each setting on its own, so one value this version doesn't understand
        /// (for example a mode added in a newer version) only resets that one setting, not all of them.
        /// </summary>
        public static AppSettings Load()
        {
            var settings = new AppSettings();
            if (!File.Exists(FilePath)) return settings;
            try
            {
                using var doc = JsonDocument.Parse(File.ReadAllText(FilePath));
                foreach (var prop in typeof(AppSettings).GetProperties())
                {
                    if (!prop.CanWrite || !doc.RootElement.TryGetProperty(prop.Name, out JsonElement value)) continue;
                    try { prop.SetValue(settings, value.Deserialize(prop.PropertyType, Options)); }
                    catch { /* unknown value: keep this one setting's default */ }
                }
            }
            catch
            {
                // Unreadable file: keep a copy so the next save doesn't silently destroy it.
                try { File.Copy(FilePath, Path.Combine(Dir, "settings.unreadable.json"), true); } catch { }
            }
            return settings;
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
