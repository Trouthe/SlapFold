//! Everything that only Linux does.

mod find;
pub mod folder;
pub mod player;

use std::ffi::OsStr;
use std::io::{Read, Result, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::{UnixListener, UnixStream};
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

pub fn open_page(url: &str) -> Result<()> {
    ask("xdg-open", &[url]).map(|_| ()).ok_or(std::io::ErrorKind::NotFound.into())
}

/// An AppImage is one file that can be swapped for a newer one. A package belongs to the system.
pub fn can_update() -> bool {
    let mine = |p: &Path| std::ffi::CString::new(p.as_os_str().as_bytes()).is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::W_OK) } == 0);
    std::env::var_os("APPIMAGE").map(PathBuf::from).is_some_and(|p| mine(&p) && p.parent().is_some_and(mine))
}

/// Opens the version that is in place now.
pub fn reopen() -> Result<()> {
    // Otherwise it would find this window, hand over to it and leave.
    let _ = std::fs::remove_file(door());
    start(&[])
}

fn door() -> PathBuf {
    crate::store::dir().join("window.sock")
}

/// File managers start the app again for each picture. This gives the picture to the window that is
/// already open, and says whether there was one.
pub fn hand_over(paths: &[PathBuf]) -> bool {
    let Ok(mut there) = UnixStream::connect(door()) else { return false };
    let list: Vec<_> = paths.iter().filter_map(|p| real(p)).map(|p| p.into_os_string().into_vec()).collect();
    there.write_all(&list.join(&0)).is_ok()
}

/// Calls `f` with the pictures that another start of the app hands over.
pub fn on_right_click(f: impl Fn(Vec<PathBuf>) + Send + Sync + 'static) {
    // Nobody answered there, or this window wouldn't have opened.
    let _ = std::fs::create_dir_all(crate::store::dir()).and_then(|_| std::fs::remove_file(door()));
    let Ok(door) = UnixListener::bind(door()) else { return };
    std::thread::spawn(move || {
        for mut caller in door.incoming().flatten() {
            let mut list = Vec::new();
            if caller.read_to_end(&mut list).is_ok() {
                f(list.split(|b| *b == 0).filter(|p| !p.is_empty()).map(|p| OsStr::from_bytes(p).into()).collect());
            }
        }
    });
}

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
    start(&["--player"])
}

fn start(args: &[&str]) -> Result<()> {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(program()?);
    c.args(args).process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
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
