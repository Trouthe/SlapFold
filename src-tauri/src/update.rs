//! Looks for a newer Slapfold when the window opens, and puts it in place when asked to.
//!
//! The only thing that leaves the computer is a request for one small file at GitHub.
//! Nothing is installed unless it carries the signature that belongs to the key in `tauri.conf.json`.

use crate::store::Store;
use crate::system;
use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

const PAGE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest");

/// The newer version, held until someone asks for it.
#[derive(Default)]
pub struct Newer(Mutex<Option<Update>>);

#[derive(Serialize)]
pub struct News {
    version: String,
    /// Whether the app can replace itself where it is now.
    here: bool,
}

async fn look(app: &AppHandle) -> Option<Update> {
    let ask = app.updater_builder().configure_client(|c| c.connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(30)));
    ask.build().ok()?.check().await.ok()?
}

/// No connection, no answer and no news all look the same: there is nothing to say.
#[tauri::command]
pub async fn newer(app: AppHandle, found: State<'_, Newer>) -> Result<Option<News>, ()> {
    let update = look(&app).await;
    let news = update.as_ref().map(|u| News { version: u.version.clone(), here: system::can_update() });
    *found.0.lock().unwrap() = update;
    Ok(news)
}

/// Downloads the newer version, puts it in place and opens it.
#[tauri::command]
pub async fn update(app: AppHandle, found: State<'_, Newer>) -> Result<(), String> {
    if !system::can_update() {
        return system::open_page(PAGE).map_err(|e| e.to_string());
    }
    let update = found.0.lock().unwrap().clone().ok_or("There is no newer version.")?;
    let (mut got, mut said) = (0, 0);
    let progress = |n: usize, all: Option<u64>| {
        got += n as u64;
        let percent = all.filter(|a| *a > 0).map_or(0, |a| got * 100 / a);
        if percent > said {
            said = percent;
            let _ = app.emit("update", percent);
        }
    };
    let file = update.download(progress, || ()).await.map_err(why)?;
    let _ = app.emit("update", 100);
    // Never in the middle of putting a sticker on a folder.
    let _turn = Store::edit();
    update.install(file).map_err(why)?;
    // Windows never gets this far: its installer closes the app, and opens the new one when it is done.
    system::reopen().map_err(|_| "The new version is in place. Close Slapfold and open it again.")?;
    app.exit(0);
    Ok(())
}

fn why(e: Error) -> String {
    match e {
        Error::Reqwest(_) | Error::Network(_) => "The new version couldn't be downloaded. Try again later.".into(),
        Error::Minisign(_) | Error::SignatureUtf8(_) | Error::Base64(_) | Error::MissingSignedVersion | Error::SignedVersionMismatch { .. } => {
            "The new version didn't pass its safety check, so nothing was changed.".into()
        }
        Error::PreviousAppNotRestored(p) => format!("The new version couldn't be put in place. Your Slapfold is now at {}.", p.display()),
        _ => format!("The new version couldn't be put in place, so nothing was changed. ({e})"),
    }
}
