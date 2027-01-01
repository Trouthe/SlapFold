//! Everything that only Linux does.

mod find;
pub mod folder;
pub mod player;

use std::ffi::OsStr;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn home() -> PathBuf {
    std::env::var_os("HOME").unwrap_or_default().into()
}

/// One of the folders every Linux desktop agrees on, such as `XDG_CONFIG_HOME`.
fn base(name: &str, usual: &str) -> PathBuf {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(usual))
}

/// Where the list of folders and the saved icons live.
pub fn data() -> PathBuf {
    base("XDG_DATA_HOME", ".local/share").join("slapfold")
}

/// The desktop has a different name in every language, so its place is written down in a file.
pub fn desktop() -> Option<PathBuf> {
    let text = std::fs::read_to_string(base("XDG_CONFIG_HOME", ".config").join("user-dirs.dirs")).unwrap_or_default();
    let line = text.lines().rev().find_map(|l| l.trim().strip_prefix("XDG_DESKTOP_DIR="));
    let place = line.map(|l| l.trim().trim_matches('"')).unwrap_or("$HOME/Desktop");
    real(&match place.strip_prefix("$HOME") {
        Some(rest) => home().join(rest.trim_start_matches('/')),
        None => place.into(),
    })
}

/// The full path, with links followed.
pub fn real(p: &Path) -> Option<PathBuf> {
    p.canonicalize().ok()
}

/// How a place is shown to people.
pub fn place(p: &Path) -> String {
    p.to_string_lossy().replacen(&*home().to_string_lossy(), "~", 1)
}

/// Runs one of the desktop's own tools and gives back what it printed.
/// An AppImage brings libraries of its own, and those tools have to find theirs instead.
fn ask<A: AsRef<OsStr>>(tool: &str, args: &[A]) -> Option<String> {
    let mut c = Command::new(tool);
    c.args(args).stdin(Stdio::null()).stderr(Stdio::null()).env("LC_ALL", "C.UTF-8");
    for name in ["LD_LIBRARY_PATH", "GIO_MODULE_DIR", "GIO_EXTRA_MODULES", "GTK_PATH"] {
        c.env_remove(name);
    }
    let out = c.output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// A path written the way links are.
fn link(p: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let letter = |b: &u8| match b {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => (*b as char).to_string(),
        b => format!("%{b:02X}"),
    };
    "file://".to_string() + &p.as_os_str().as_bytes().iter().map(letter).collect::<String>()
}

/// True if this is one of the desktops named, such as `KDE`.
fn on(names: &[&str]) -> bool {
    let now = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    now.split(':').any(|d| names.iter().any(|n| d.eq_ignore_ascii_case(n)))
}

pub fn show(p: &Path) -> Result<()> {
    let files = "org.freedesktop.FileManager1";
    let (path, method, list) = ("/org/freedesktop/FileManager1", format!("{files}.ShowItems"), format!("['{}']", link(p)));
    let call = ["call", "--session", "--dest", files, "--object-path", path, "--method", &method, &list, ""];
    if ask("gdbus", &call).is_none() {
        ask("xdg-open", &[p.parent().unwrap_or(p)]);
    }
    Ok(())
}

/// Linux lets any app change the folders that belong to you, so there is nothing to allow.
pub fn open_permission() -> Result<()> {
    Ok(())
}

/// File managers start the app with the picture, so there is nothing to listen for.
pub fn on_right_click(_: impl Fn(Vec<PathBuf>) + Send + Sync + 'static) {}

/// Terminals already see what the app prints.
pub fn use_terminal() {}

/// The file to start Slapfold with. An AppImage runs from a place that is gone once it closes.
fn program() -> Result<PathBuf> {
    std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file()).map_or_else(std::env::current_exe, Ok)
}

/// True once the app sits somewhere it will still be after a restart.
pub fn settled() -> bool {
    program().is_ok_and(|p| p.starts_with("/usr") || p.starts_with("/opt") || (std::env::var_os("APPIMAGE").is_some() && !p.starts_with(std::env::temp_dir())))
}

/// Starts the player at login, or stops doing so.
pub fn start_at_login(on: bool) -> Result<()> {
    let file = base("XDG_CONFIG_HOME", ".config").join("autostart/slapfold.desktop");
    if !on {
        return if file.exists() { std::fs::remove_file(file) } else { Ok(()) };
    }
    let exe = program()?.to_string_lossy().replace('\\', r"\\\\").replace('"', r#"\\""#).replace('`', r"\\`").replace('$', r"\\$").replace('%', "%%");
    let text = format!("[Desktop Entry]\nType=Application\nName=Slapfold\nComment=Keeps the stickers on your desktop moving\nIcon=slapfold\nExec=\"{exe}\" --player\nNoDisplay=true\n");
    if std::fs::read_to_string(&file).ok().as_deref() == Some(&text) {
        return Ok(());
    }
    std::fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
    std::fs::write(file, text)
}

/// Starts the player on its own, so it carries on when the window closes.
pub fn start_player() -> Result<()> {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(program()?);
    c.arg("--player").process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.spawn().map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_written_safely() {
        assert_eq!(link(Path::new("/home/me/My 100% földer")), "file:///home/me/My%20100%25%20f%C3%B6lder");
    }
}
