//! Starting with the session of the person. The system has the only record of
//! it, so that what it says there is always what Ferrix shows.

use std::io;
#[cfg(not(windows))]
use std::path::PathBuf;

/// Starts without a window.
pub(crate) const HIDDEN: &str = "--hidden";

/// The program to start. An `AppImage` is somewhere else each time it runs.
fn program() -> io::Result<String> {
    if let Some(image) = std::env::var_os("APPIMAGE") {
        return image.into_string().map_err(|_| io::ErrorKind::InvalidData.into());
    }
    let path = std::env::current_exe()?;
    path.into_os_string().into_string().map_err(|_| io::ErrorKind::InvalidData.into())
}

/// Whether Ferrix can do this here. In a Flatpak, the system would have to be
/// asked another way.
pub(crate) fn possible() -> bool {
    !cfg!(any(target_os = "android", target_os = "ios"))
        && std::env::var_os("FLATPAK_ID").is_none()
        && program().is_ok()
}

#[cfg(windows)]
mod system {
    use std::io;

    use winreg::RegKey;
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

    pub(super) fn is_on() -> bool {
        let run = RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN);
        run.is_ok_and(|run| run.get_value::<String, _>("Ferrix").is_ok())
    }

    pub(super) fn set(program: Option<&str>) -> io::Result<()> {
        let run = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN, KEY_SET_VALUE)?;
        match program {
            Some(program) => run.set_value("Ferrix", &format!("\"{program}\" {}", super::HIDDEN)),
            None => run.delete_value("Ferrix"),
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::{fs, io};

    pub(super) fn is_on() -> bool {
        super::file().is_some_and(|file| file.exists())
    }

    pub(super) fn set(program: Option<&str>) -> io::Result<()> {
        let file = super::file().ok_or(io::ErrorKind::NotFound)?;
        let Some(program) = program else { return fs::remove_file(file) };
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(file, super::entry(program))
    }
}

#[cfg(target_os = "macos")]
fn file() -> Option<PathBuf> {
    let dirs = directories::BaseDirs::new()?;
    Some(dirs.home_dir().join("Library/LaunchAgents/chat.ferrix.Ferrix.plist"))
}

#[cfg(target_os = "macos")]
fn entry(program: &str) -> String {
    let mut escaped = String::new();
    ferrix_irc::format::escape(program, &mut escaped);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>chat.ferrix.Ferrix</string>
  <key>ProgramArguments</key><array><string>{escaped}</string><string>{HIDDEN}</string></array>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#
    )
}

#[cfg(not(any(windows, target_os = "macos")))]
fn file() -> Option<PathBuf> {
    Some(directories::BaseDirs::new()?.config_dir().join("autostart/chat.ferrix.Ferrix.desktop"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn entry(program: &str) -> String {
    // First the rules for the command, then those for every text in the file.
    let mut quoted = String::new();
    for c in program.chars() {
        match c {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', '\\', c]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
        if c == '\\' {
            quoted.push('\\');
        }
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=Ferrix\nExec=\"{quoted}\" {HIDDEN}\nIcon=chat.ferrix.Ferrix\nTerminal=false\n"
    )
}

pub(crate) fn is_on() -> bool {
    system::is_on()
}

pub(crate) fn set(on: bool) -> io::Result<()> {
    if on {
        return system::set(Some(&program()?));
    }
    if is_on() { system::set(None) } else { Ok(()) }
}

#[cfg(all(test, not(any(windows, target_os = "macos"))))]
mod tests {
    use super::entry;

    #[test]
    fn paths_are_quoted() {
        let line = |path| entry(path).lines().find(|line| line.starts_with("Exec=")).unwrap().to_owned();
        assert_eq!(line("/opt/a b/ferrix"), "Exec=\"/opt/a b/ferrix\" --hidden");
        assert_eq!(line("/a$b%c"), r#"Exec="/a\\$b%%c" --hidden"#);
        assert_eq!(line(r"/a\b"), r#"Exec="/a\\\\b" --hidden"#);
    }
}
