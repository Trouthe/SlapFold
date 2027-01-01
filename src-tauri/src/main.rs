#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(any(target_os = "macos", windows)))]
compile_error!("Slapfold runs on Mac and Windows so far. Linux is next.");

mod app;
mod art;
mod foil;
mod git;
mod grid;
mod login;
mod look;
mod store;
mod studio;
mod update;
#[cfg(target_os = "macos")]
#[path = "mac/mod.rs"]
mod system;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod system;

use system::{folder, player};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--player") => player::run(),
        // The installer uses this, because Windows can't replace a program that is running.
        #[cfg(windows)]
        Some("--stop") => player::stop(),
        Some("make" | "set" | "undo" | "list") => {
            system::use_terminal();
            if let Err(e) = command(&args) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        // Anything else is a picture or folder that was dropped on the app.
        _ => app::run(args.iter().map(Into::into).collect()),
    }
}

/// The same things the window does, for scripts and for testing:
///   slapfold make PICTURE ICON.png [LOOK]
///   slapfold set PICTURE FOLDER [LOOK] [FPS]
///   slapfold undo FOLDER
///   slapfold list
/// LOOK is `sticker`, `foil`, `original`, or the full settings as JSON.
fn command(args: &[String]) -> Result<(), String> {
    let arg = |i: usize| args.get(i).map(String::as_str);
    let need = |i: usize, what: &str| arg(i).ok_or(format!("Missing: {what}"));
    let look = |i: usize| match arg(i).unwrap_or("sticker") {
        json if json.starts_with('{') => serde_json::from_str(json).map_err(|e| format!("That look can't be read: {e}")),
        name => studio::named(name),
    };
    let read = |p: &str| std::fs::read(p).map_err(|e| format!("{p}: {e}"));
    match args[0].as_str() {
        "make" => {
            let (picture, out, look) = (need(1, "a picture")?, need(2, "where to save the icon")?, look(3)?);
            let mut s = studio::Studio::default();
            s.open(&read(picture)?)?;
            std::fs::write(out, store::png(&s.paint(&look, look::FULL, 0.0)?)).map_err(|e| e.to_string())
        }
        "set" => {
            let (picture, folder, look) = (need(1, "a picture")?, need(2, "a folder")?, look(3)?);
            let fps = arg(4).map(|f| f.parse().map_err(|_| "FPS should be a number.")).transpose()?;
            let mut s = studio::Studio::default();
            s.open(&read(picture)?)?;
            let icon = s.paint(&look, look::FULL, 0.0)?;
            let mut store = store::Store::edit()?;
            store.put(folder.as_ref(), &icon, &look, s.shape(), fps)?;
            player::nudge();
            Ok(())
        }
        "undo" => {
            let folder = system::real(need(1, "a folder")?.as_ref()).ok_or("This folder can't be found.")?;
            let mut store = store::Store::edit()?;
            let id = store.list.folders.iter().find(|e| e.path == folder).map(|e| e.id.clone());
            store.undo(&id.ok_or("Slapfold hasn't changed this folder.")?)?;
            player::nudge();
            Ok(())
        }
        _ => {
            for e in store::Store::open()?.list.folders {
                println!("{}\t{}", e.path.display(), e.fps.map_or("still".into(), |f| format!("{f} fps")));
            }
            Ok(())
        }
    }
}
