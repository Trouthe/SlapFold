//! Starts the desktop player, now and after each restart.

use crate::player;
use crate::store::Store;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const LABEL: &str = "io.github.trouthe.slapfold.player";

fn agent() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Library/LaunchAgents").join(format!("{LABEL}.plist")))
}

/// True once the app sits somewhere it will still be after a restart.
pub fn settled() -> bool {
    std::env::current_exe().is_ok_and(|p| {
        let home = std::env::var_os("HOME").map(|h| Path::new(&h).join("Applications"));
        p.starts_with("/Applications") || home.is_some_and(|h| p.starts_with(h))
    })
}

/// Makes the player and its start-up entry match the list of folders.
pub fn follow(store: &Store) -> Result<(), String> {
    let moving = store.list.folders.iter().any(|e| e.moves());
    let file = agent().ok_or("Your home folder can't be found.")?;
    if moving && store.list.at_login && settled() {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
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
        if std::fs::read_to_string(&file).ok().as_deref() != Some(&text) {
            let write = || {
                std::fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
                std::fs::write(&file, &text)
            };
            write().map_err(|e: std::io::Error| format!("Slapfold couldn't be set to start at login: {e}"))?;
        }
    } else if file.exists() {
        std::fs::remove_file(&file).map_err(|e| format!("Slapfold couldn't be taken out of login: {e}"))?;
    }
    if player::running() {
        player::nudge();
    } else if moving {
        use std::os::unix::process::CommandExt;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Command::new(exe)
            .arg("--player")
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("The animation couldn't be started: {e}"))?;
    }
    Ok(())
}
