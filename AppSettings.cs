using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Security;
using System.Security.Principal;
using System.Text;
using System.Text.Json;
using System.Xml.Linq;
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

    /// <summary>
    /// "Start with Windows" via a per-user Task Scheduler task that runs at sign-in.
    /// Older versions used the Run key, but Windows stops working through that list when other
    /// startup apps are slow, so entries near the end can be skipped.
    /// </summary>
    public static class Autostart
    {
        const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
        const string ValueName = "OledGuard";
        const string TaskName = "OLED Guard";

        public static bool IsEnabled() => RegisteredExe() != null;

        /// <summary>True if startup still uses the old Run key entry.</summary>
        public static bool UsesRunKey()
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunKey);
            return key?.GetValue(ValueName) is string;
        }

        public static void Set(bool enabled)
        {
            using (var key = Registry.CurrentUser.CreateSubKey(RunKey)) key.DeleteValue(ValueName, false);

            if (!enabled)
            {
                Schtasks($"/Delete /TN \"{TaskName}\" /F", throwOnError: false);
                return;
            }

            string file = Path.Combine(Path.GetTempPath(), $"OledGuard-task-{Environment.ProcessId}.xml");
            File.WriteAllText(file, TaskXml(Environment.ProcessPath!), Encoding.Unicode);
            try { Schtasks($"/Create /TN \"{TaskName}\" /XML \"{file}\" /F", throwOnError: true); }
            finally { try { File.Delete(file); } catch { } }
        }

        /// <summary>The exe the startup entry points at, or null.</summary>
        public static string? RegisteredExe()
        {
            string? xml = Schtasks($"/Query /TN \"{TaskName}\" /XML", throwOnError: false);
            if (xml != null)
            {
                try
                {
                    string? cmd = XDocument.Parse(xml).Descendants().FirstOrDefault(e => e.Name.LocalName == "Command")?.Value;
                    if (!string.IsNullOrWhiteSpace(cmd)) return cmd.Trim().Trim('"');
                }
                catch { /* unreadable task: fall through */ }
            }

            using var key = Registry.CurrentUser.OpenSubKey(RunKey);
            return key?.GetValue(ValueName) is string run ? run.Split('"', StringSplitOptions.RemoveEmptyEntries)[0].Trim() : null;
        }

        static string TaskXml(string exe)
        {
            string user = SecurityElement.Escape(WindowsIdentity.GetCurrent().Name);
            string cmd = SecurityElement.Escape(exe);
            string dir = SecurityElement.Escape(Path.GetDirectoryName(exe) ?? "");
            return $"""
                <?xml version="1.0" encoding="UTF-16"?>
                <Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
                  <RegistrationInfo><Description>Starts OLED Guard in the tray when you sign in.</Description></RegistrationInfo>
                  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
                  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
                  <Settings>
                    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
                    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
                    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
                    <AllowHardTerminate>false</AllowHardTerminate>
                    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
                    <Priority>5</Priority>
                    <Enabled>true</Enabled>
                  </Settings>
                  <Actions Context="Author"><Exec><Command>"{cmd}"</Command><Arguments>--tray</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>
                </Task>
                """;
        }

        static string? Schtasks(string args, bool throwOnError)
        {
            var psi = new ProcessStartInfo("schtasks.exe", args)
            {
                UseShellExecute = false, CreateNoWindow = true,
                RedirectStandardOutput = true, RedirectStandardError = true
            };
            using var p = Process.Start(psi)!;
            string output = p.StandardOutput.ReadToEnd();
            string error = p.StandardError.ReadToEnd();
            p.WaitForExit();
            if (p.ExitCode == 0) return output;
            if (throwOnError) throw new InvalidOperationException(error.Trim());
            return null;
        }
    }

    /// <summary>Start menu entry, so the app shows up in Windows search.</summary>
    public static class StartMenu
    {
        static string LinkPath => Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.Programs), "OLED Guard.lnk");

        /// <summary>Creates the shortcut, or repoints it if the exe it pointed at no longer exists.</summary>
        public static void Ensure()
        {
            string exe = Environment.ProcessPath!;
            Type? shellType = Type.GetTypeFromProgID("WScript.Shell");
            if (shellType == null) return;
            dynamic shell = Activator.CreateInstance(shellType)!;
            try
            {
                if (File.Exists(LinkPath))
                {
                    dynamic existing = shell.CreateShortcut(LinkPath);
                    string target = existing.TargetPath;
                    if (File.Exists(target)) return;   // a working shortcut: leave it alone
                }
                dynamic link = shell.CreateShortcut(LinkPath);
                link.TargetPath = exe;
                link.WorkingDirectory = Path.GetDirectoryName(exe);
                link.IconLocation = exe + ",0";
                link.Description = "Protects OLED screens from burn-in while you're away";
                link.Save();
            }
            finally { System.Runtime.InteropServices.Marshal.FinalReleaseComObject(shell); }
        }
    }
}
