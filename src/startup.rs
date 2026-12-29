//! "Start with Windows" (a per-user Task Scheduler task) and the Start menu entry.
//! A task is used because Windows can stop working through the Run key list when other startup apps are slow.

use std::{fs, os::windows::process::CommandExt, path::Path, process::Command};
use windows::{
    Win32::{
        Storage::FileSystem::*,
        System::{Com::*, Registry::*},
        UI::Shell::{IShellLinkW, ShellLink},
    },
    core::{HSTRING, Interface, Result, w},
};

const TASK: &str = "OLED Guard";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn schtasks(args: &[&str]) -> std::result::Result<String, String> {
    let out = Command::new("schtasks.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
    }
}

pub fn is_enabled() -> bool {
    schtasks(&["/Query", "/TN", TASK]).is_ok()
}

/// Points an enabled task at this exe if the one it starts is gone or is an older OLED Guard.
pub fn repair() -> std::result::Result<bool, String> {
    let Ok(xml) = schtasks(&["/Query", "/TN", TASK, "/XML"]) else { return Ok(false) };
    let registered = command(&xml).unwrap_or_default();
    if registered.eq_ignore_ascii_case(&exe()) || (Path::new(&registered).exists() && version(&registered) >= version(&exe())) {
        return Ok(false);
    }
    set(true).map(|()| true)
}

/// The exe path in a task's XML.
fn command(xml: &str) -> Option<String> {
    let start = xml.find("<Command>")? + "<Command>".len();
    let raw = &xml[start..start + xml[start..].find("</Command>")?];
    let text = raw.replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
    Some(text.trim().trim_matches('"').to_owned())
}

fn version(path: &str) -> u64 {
    unsafe {
        let file = HSTRING::from(path);
        let mut data = vec![0u8; GetFileVersionInfoSizeW(&file, None) as usize];
        if data.is_empty() || GetFileVersionInfoW(&file, None, data.len() as u32, data.as_mut_ptr().cast()).is_err() {
            return 0;
        }
        let (mut info, mut len) = (std::ptr::null_mut(), 0);
        if !VerQueryValueW(data.as_ptr().cast(), w!("\\"), &mut info, &mut len).as_bool() || info.is_null() {
            return 0;
        }
        let v = &*info.cast::<VS_FIXEDFILEINFO>();
        (v.dwFileVersionMS as u64) << 32 | v.dwFileVersionLS as u64
    }
}

pub fn set(enabled: bool) -> std::result::Result<(), String> {
    remove_run_key();
    if !enabled {
        return if is_enabled() { schtasks(&["/Delete", "/TN", TASK, "/F"]).map(drop) } else { Ok(()) };
    }
    let file = std::env::temp_dir().join(format!("OledGuard-task-{}.xml", std::process::id()));
    let utf16: Vec<u8> =
        std::iter::once(0xFEFF).chain(task_xml().encode_utf16()).flat_map(u16::to_le_bytes).collect();
    fs::write(&file, utf16).map_err(|e| e.to_string())?;
    let result = schtasks(&["/Create", "/TN", TASK, "/XML", &file.to_string_lossy(), "/F"]);
    let _ = fs::remove_file(&file);
    result.map(drop)
}

fn exe() -> String {
    std::env::current_exe().unwrap_or_default().to_string_lossy().into_owned()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn task_xml() -> String {
    let var = |n| std::env::var(n).unwrap_or_default();
    let user = escape(&format!("{}\\{}", var("USERDOMAIN"), var("USERNAME")));
    let exe = exe();
    let dir = escape(&Path::new(&exe).parent().unwrap_or(Path::new("")).to_string_lossy());
    let exe = escape(&exe);
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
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
  <Actions Context="Author"><Exec><Command>"{exe}"</Command><Arguments>--tray</Arguments><WorkingDirectory>{dir}</WorkingDirectory></Exec></Actions>
</Task>"#
    )
}

/// Versions before 1.2.3 started from the Run key.
fn remove_run_key() {
    unsafe {
        let _ = RegDeleteKeyValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            w!("OledGuard"),
        );
    }
}

/// Start menu shortcut, so the app shows up in Windows search. COM must be initialized.
pub fn ensure_shortcut() -> Result<()> {
    let link = format!(
        "{}\\Microsoft\\Windows\\Start Menu\\Programs\\OLED Guard.lnk",
        std::env::var("APPDATA").unwrap_or_default()
    );
    let exe = exe();
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = shell.cast()?;
        if Path::new(&link).exists() && file.Load(&HSTRING::from(&link), STGM_READ).is_ok() {
            let mut target = [0u16; 512];
            shell.GetPath(&mut target, std::ptr::null_mut(), 0)?;
            let len = target.iter().position(|&c| c == 0).unwrap_or(0);
            if Path::new(&String::from_utf16_lossy(&target[..len])).exists() {
                return Ok(()); // a working shortcut: leave it alone
            }
        }
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shell.SetPath(&HSTRING::from(&exe))?;
        shell.SetIconLocation(&HSTRING::from(&exe), 0)?;
        shell.SetDescription(w!("Protects OLED screens from burn-in while you're away"))?;
        shell.cast::<IPersistFile>()?.Save(&HSTRING::from(&link), true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_task_command() {
        let xml = "<Exec><Command>\"C:\\A &amp; B\\OledGuard.exe\"</Command></Exec>";
        assert_eq!(command(xml).as_deref(), Some("C:\\A & B\\OledGuard.exe"));
        assert_eq!(command("<Task/>"), None);
    }

    #[test]
    fn reads_file_versions() {
        assert!(version("C:\\Windows\\explorer.exe") > 10 << 48);
        assert_eq!(version("C:\\nope.exe"), 0);
    }
}
