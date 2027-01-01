//! Everything that only a Mac does.

pub mod folder;
pub mod player;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const LABEL: &str = "io.github.trouthe.slapfold.player";

fn home() -> PathBuf {
    std::env::var_os("HOME").unwrap_or_default().into()
}

/// Where the list of folders and the saved icons live.
pub fn data() -> PathBuf {
    home().join("Library/Application Support/Slapfold")
}

pub fn desktop() -> Option<PathBuf> {
    real(&home().join("Desktop"))
}

/// The full path, with links followed.
pub fn real(p: &Path) -> Option<PathBuf> {
    p.canonicalize().ok()
}

/// How a place is shown to people.
pub fn place(p: &Path) -> String {
    p.to_string_lossy().replacen(&*home().to_string_lossy(), "~", 1)
}

pub fn show(p: &Path) -> std::io::Result<()> {
    Command::new("/usr/bin/open").arg("-R").arg(p).spawn().map(|_| ())
}

/// Opens the page that lists Slapfold once macOS has asked about it.
pub fn open_permission() -> std::io::Result<()> {
    let page = "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation";
    Command::new("/usr/bin/open").arg(page).spawn().map(|_| ())
}

/// Terminals already see what the app prints.
pub fn use_terminal() {}

/// True once the app sits somewhere it will still be after a restart.
pub fn settled() -> bool {
    std::env::current_exe().is_ok_and(|p| p.starts_with("/Applications") || p.starts_with(home().join("Applications")))
}

/// Starts the player at login, or stops doing so.
pub fn start_at_login(on: bool) -> std::io::Result<()> {
    let file = home().join("Library/LaunchAgents").join(format!("{LABEL}.plist"));
    if !on {
        return if file.exists() { std::fs::remove_file(file) } else { Ok(()) };
    }
    let exe = std::env::current_exe()?;
    let exe = exe.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;");
    let text = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key><string>{LABEL}</string>
	<key>ProgramArguments</key><array><string>{exe}</string><string>--player</string></array>
	<key>RunAtLoad</key><true/>
	<key>ProcessType</key><string>Interactive</string>
	<key>AssociatedBundleIdentifiers</key><string>io.github.trouthe.slapfold</string>
</dict>
</plist>
"#
    );
    if std::fs::read_to_string(&file).ok().as_deref() == Some(&text) {
        return Ok(());
    }
    std::fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
    std::fs::write(file, text)
}

/// Starts the player on its own, so it carries on when the window closes.
pub fn start_player() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(std::env::current_exe()?);
    c.arg("--player").process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.spawn().map(|_| ())
}
