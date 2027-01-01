//! The window, and everything it can ask for.
//!
//! Every command runs away from the main thread. macOS can stop to ask "may Slapfold use your Desktop?"
//! at any file, and the window has to keep drawing while that question is on screen.

use crate::look::{Look, FULL};
use crate::store::{self, Store};
use crate::studio::{Opened, Studio};
use crate::{folder, login, player, system, update};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

type Desk<'a> = State<'a, Mutex<Studio>>;
type Said<T> = Result<T, String>;

/// Things dropped on the app's icon, held until the window asks for them.
struct Waiting(Mutex<Vec<PathBuf>>);

/// Pictures the window turns into PNG first, because its browser engine already knows how to read them.
const BY_WINDOW: [&str; 4] = ["svg", "heic", "heif", "avif"];
const PICTURES: [&str; 13] = ["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "svg", "heic", "heif", "avif", "jfif"];

fn ending(p: &Path) -> String {
    p.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().replace(':', "/")
}

#[derive(Serialize)]
struct Dropped {
    folders: Vec<PathBuf>,
    picture: Option<PathBuf>,
    convert: bool,
    other: usize,
}

/// Sorts dropped things into folders and a picture.
#[tauri::command(async)]
fn sort_out(paths: Vec<PathBuf>) -> Dropped {
    let (folders, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|p| p.is_dir());
    let (mut pictures, other): (Vec<_>, Vec<_>) = files.into_iter().partition(|p| PICTURES.contains(&ending(p).as_str()));
    let picture = (!pictures.is_empty()).then(|| pictures.swap_remove(0));
    let convert = picture.as_ref().is_some_and(|p| BY_WINDOW.contains(&ending(p).as_str()));
    Dropped { folders, picture, convert, other: other.len() }
}

#[tauri::command(async)]
fn waiting(held: State<Waiting>) -> Vec<PathBuf> {
    std::mem::take(&mut *held.0.lock().unwrap())
}

fn read_picture(path: &Path) -> Said<Vec<u8>> {
    if !PICTURES.contains(&ending(path).as_str()) {
        return Err("This kind of file isn't a picture.".into());
    }
    if std::fs::metadata(path).map_err(|_| "This picture can't be found.")?.len() > 200_000_000 {
        return Err("This picture is too big. Try one under 200 MB.".into());
    }
    std::fs::read(path).map_err(|e| format!("This picture can't be read: {e}"))
}

#[tauri::command(async)]
fn picture_bytes(path: PathBuf) -> Said<Response> {
    read_picture(&path).map(Response::new)
}

#[tauri::command(async)]
fn open_picture(path: PathBuf, studio: Desk) -> Said<Opened> {
    studio.lock().unwrap().open(&read_picture(&path)?)
}

/// For pictures that came from the window itself, such as a pasted one.
#[tauri::command(async)]
fn open_bytes(request: Request, studio: Desk) -> Said<Opened> {
    match request.body() {
        InvokeBody::Raw(b) => studio.lock().unwrap().open(b),
        _ => Err("No picture arrived.".into()),
    }
}

/// Raw pixels, ready for a canvas.
#[tauri::command(async)]
fn preview(look: Look, size: usize, t: f32, studio: Desk) -> Said<Response> {
    Ok(Response::new(studio.lock().unwrap().paint(&look, size, t)?.into_raw()))
}

#[tauri::command(async)]
fn choose_picture(app: AppHandle) -> Option<PathBuf> {
    app.dialog().file().add_filter("Pictures", &PICTURES).blocking_pick_file()?.into_path().ok()
}

#[tauri::command(async)]
fn choose_folders(app: AppHandle) -> Vec<PathBuf> {
    let picked = app.dialog().file().blocking_pick_folders().unwrap_or_default();
    picked.into_iter().filter_map(|p| p.into_path().ok()).collect()
}

#[tauri::command(async)]
fn save_png(app: AppHandle, look: Look, studio: Desk) -> Said<Option<String>> {
    let Some(p) = app.dialog().file().set_file_name("sticker.png").add_filter("PNG", &["png"]).blocking_save_file() else {
        return Ok(None);
    };
    let p = p.into_path().map_err(|e| e.to_string())?;
    let icon = studio.lock().unwrap().paint(&look, FULL, 0.0)?;
    std::fs::write(&p, store::png(&icon)).map_err(|e| format!("The picture couldn't be saved: {e}"))?;
    Ok(Some(name(&p)))
}

#[derive(Serialize)]
struct Outcome {
    done: Vec<String>,
    /// How many of them will move.
    moving: usize,
    failed: Vec<(String, String)>,
}

#[tauri::command(async)]
fn put(folders: Vec<PathBuf>, look: Look, fps: Option<u32>, studio: Desk) -> Said<Outcome> {
    let fps = fps.filter(|_| player::can_move());
    let mut store = Store::edit()?;
    let mut studio = studio.lock().unwrap();
    let icon = studio.paint(&look, FULL, 0.0)?;
    let mut out = Outcome { done: Vec::new(), moving: 0, failed: Vec::new() };
    for f in &folders {
        match store.put(f, &icon, &look, studio.shape(), fps) {
            Ok(()) => {
                out.done.push(name(f));
                out.moving += store.list.folders[0].moves() as usize;
            }
            Err(e) => out.failed.push((name(f), e)),
        }
    }
    login::follow(&store)?;
    Ok(out)
}

/// Some desktops on Linux leave no way to do it.
#[tauri::command(async)]
fn can_move() -> bool {
    player::can_move()
}

#[derive(Serialize)]
struct Last {
    look: Look,
    fps: Option<u32>,
}

#[tauri::command(async)]
fn last_look() -> Said<Option<Last>> {
    Ok(Store::open()?.list.last.map(|(look, fps)| Last { look, fps }))
}

#[derive(Serialize)]
struct Row {
    id: String,
    name: String,
    place: String,
    fps: Option<u32>,
    /// `on`, `lost` when something wiped the icon, or `gone` when the folder has moved.
    state: &'static str,
}

#[derive(Serialize)]
struct Folders {
    rows: Vec<Row>,
    at_login: bool,
    settled: bool,
    /// Finder said no when the player asked where the icons are.
    blocked: bool,
    /// How many wiped stickers were put back just now.
    mended: usize,
}

#[tauri::command(async)]
fn folders() -> Said<Folders> {
    let mended = Store::mend(|_| true);
    let s = Store::open()?;
    let able = player::can_move();
    let row = |e: &store::Entry| Row {
        id: e.id.clone(),
        name: name(&e.path),
        place: e.path.parent().map(system::place).unwrap_or_default(),
        fps: e.fps.filter(|_| able && e.moves()),
        state: if !e.path.is_dir() {
            "gone"
        } else if folder::has_icon(&e.path) {
            "on"
        } else {
            "lost"
        },
    };
    let blocked = s.list.folders.iter().any(|e| e.moves())
        && std::fs::read_to_string(s.dir.join("player.json")).is_ok_and(|t| t.contains("-1743"));
    Ok(Folders { rows: s.list.folders.iter().map(row).collect(), at_login: s.list.at_login, settled: system::settled(), blocked, mended })
}

#[tauri::command(async)]
fn thumb(id: String) -> Said<Response> {
    let s = Store::open()?;
    let e = s.list.folders.iter().find(|e| e.id == id).ok_or("Not on the list.")?;
    let im = image::open(s.files(&e.id).join("icon.png")).map_err(|e| e.to_string())?;
    Ok(Response::new(store::png(&im.thumbnail(96, 96).into_rgba8())))
}

#[tauri::command(async)]
fn undo(id: String) -> Said<()> {
    let mut s = Store::edit()?;
    s.undo(&id)?;
    login::follow(&s)
}

#[tauri::command(async)]
fn put_back(id: String) -> Said<()> {
    let mut s = Store::edit()?;
    s.again(&id)?;
    login::follow(&s)
}

#[tauri::command(async)]
fn at_login(on: bool) -> Said<()> {
    let mut s = Store::edit()?;
    s.list.at_login = on;
    s.save()?;
    login::follow(&s)
}

#[tauri::command(async)]
fn show_folder(id: String) -> Said<()> {
    let s = Store::open()?;
    let e = s.list.folders.iter().find(|e| e.id == id).ok_or("Not on the list.")?;
    system::show(&e.path).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn open_permission() -> Said<()> {
    system::open_permission().map_err(|e| e.to_string())
}

/// Things that reach a window that is already open, such as a picture someone right-clicked.
fn arrived(app: &AppHandle, paths: impl IntoIterator<Item = PathBuf>) {
    app.state::<Waiting>().0.lock().unwrap().extend(paths.into_iter().filter(|p| p.exists()));
    let _ = app.emit("waiting", ());
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize().and_then(|_| w.set_focus());
    }
}

pub fn run(dropped: Vec<PathBuf>) {
    #[cfg(target_os = "linux")]
    if system::hand_over(&dropped) {
        return;
    }
    let dropped = dropped.into_iter().filter(|p| p.exists()).collect();
    let app = tauri::Builder::default();
    // Windows opens another copy each time, so that one hands over and leaves. A Mac asks one that is
    // already running, which can be the player.
    #[cfg(windows)]
    let app = app.plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
        arrived(app, args.iter().skip(1).map(|a| Path::new(&cwd).join(a)))
    }));
    app
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Mutex::new(Studio::default()))
        .manage(Waiting(Mutex::new(dropped)))
        .manage(update::Newer::default())
        .invoke_handler(tauri::generate_handler![
            sort_out,
            waiting,
            picture_bytes,
            open_picture,
            can_move,
            open_bytes,
            preview,
            choose_picture,
            choose_folders,
            save_png,
            put,
            last_look,
            folders,
            thumb,
            undo,
            put_back,
            at_login,
            show_folder,
            open_permission,
            update::newer,
            update::update
        ])
        .setup(|app| {
            // Carry on with folders that were moving before, for example after an update.
            std::thread::spawn(|| {
                player::retire_old();
                if let Ok(s) = Store::open() {
                    let _ = login::follow(&s);
                }
            });
            let handle = app.handle().clone();
            system::on_right_click(move |paths| arrived(&handle, paths));
            #[cfg(target_os = "macos")]
            player::on_passed_on({
                let handle = app.handle().clone();
                move |paths| arrived(&handle, paths)
            });
            app.get_webview_window("main").map(|w| w.show()).transpose()?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Slapfold couldn't open its window")
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = _event {
                arrived(_app, urls.iter().filter_map(|u| u.to_file_path().ok()));
            }
        });
}

#[cfg(test)]
mod tests {
    /// Leaving this out makes macOS refuse without asking, and stickers never move.
    #[test]
    fn the_app_may_ask_finder() {
        assert!(include_str!("../Entitlements.plist").contains("com.apple.security.automation.apple-events"));
        assert!(include_str!("../tauri.conf.json").contains("\"entitlements\": \"Entitlements.plist\""));
        assert!(include_str!("../Info.plist").contains("NSAppleEventsUsageDescription"));
    }
}
