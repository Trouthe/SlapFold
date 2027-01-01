//! Everything that only Windows does.

pub mod folder;
pub mod player;

use image::{imageops, ImageBuffer, Rgba, RgbaImage};
use std::ffi::OsStr;
use std::io::{Error, Result};
use std::os::windows::{ffi::OsStrExt, process::CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use windows::core::{w, GUID, PCWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
use windows::Win32::UI::Shell::*;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Slapfold");

/// Text the way Windows wants it: 16 bits a letter, with a zero at the end.
pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn known(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string();
        CoTaskMemFree(Some(p.0.cast()));
        s.ok().map(PathBuf::from)
    }
}

/// Where the list of folders and the icons live. Folders point at icons in here, so it is kept
/// apart from the program: removing or updating Slapfold never takes anyone's stickers away.
pub fn data() -> PathBuf {
    known(&FOLDERID_LocalAppData).unwrap_or_default().join("Trouthe").join("Slapfold")
}

/// Asks Windows, because OneDrive often moves the desktop.
pub fn desktop() -> Option<PathBuf> {
    real(&known(&FOLDERID_Desktop)?)
}

/// The full path, with links followed, written the way people and Explorer write it.
pub fn real(p: &Path) -> Option<PathBuf> {
    let p = p.canonicalize().ok()?;
    let s = p.to_string_lossy();
    Some(match (s.strip_prefix(r"\\?\UNC\"), s.strip_prefix(r"\\?\")) {
        (Some(share), _) => format!(r"\\{share}").into(),
        (_, Some(rest)) if rest.as_bytes().get(1) == Some(&b':') => rest.into(),
        _ => p.clone(),
    })
}

/// How a place is shown to people.
pub fn place(p: &Path) -> String {
    let home = known(&FOLDERID_Profile).unwrap_or_default();
    p.strip_prefix(&home).ok().filter(|r| r.parent().is_some()).unwrap_or(p).display().to_string()
}

pub fn show(p: &Path) -> Result<()> {
    Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn().map(|_| ())
}

/// Windows lets any app ask where the icons are, so there is nothing to allow.
pub fn open_permission() -> Result<()> {
    Ok(())
}

/// The installer adds "Make a folder sticker" to the menu. It starts the app with the picture's name,
/// so there is nothing to listen for.
pub fn on_right_click(_: impl Fn(Vec<PathBuf>) + Send + Sync + 'static) {}

pub fn open_page(url: &str) -> Result<()> {
    Command::new("explorer.exe").arg(url).spawn().map(|_| ())
}

/// The installer always puts the app in the same place, so a copy kept elsewhere can't replace itself.
pub fn can_update() -> bool {
    settled()
}

/// The installer does this.
pub fn reopen() -> Result<()> {
    Ok(())
}

/// A windowed program has no terminal of its own, so what it prints needs the one it was started from.
pub fn use_terminal() {
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// True once the app is installed, so it will still be there after a restart.
pub fn settled() -> bool {
    let places = [&FOLDERID_LocalAppData, &FOLDERID_ProgramFiles];
    let temp = real(&std::env::temp_dir());
    std::env::current_exe().ok().and_then(|p| real(&p)).is_some_and(|exe| {
        places.iter().filter_map(|f| real(&known(f)?)).any(|f| exe.starts_with(f)) && !temp.is_some_and(|t| exe.starts_with(t))
    })
}

/// Starts the player at login, or stops doing so.
pub fn start_at_login(on: bool) -> Result<()> {
    let done = |e: WIN32_ERROR| if e.is_ok() { Ok(()) } else { Err(Error::from_raw_os_error(e.0 as i32)) };
    if !on {
        let e = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) };
        return if e == ERROR_FILE_NOT_FOUND { Ok(()) } else { done(e) };
    }
    let line = wide(format!("\"{}\" --player", std::env::current_exe()?.display()));
    done(unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(line.as_ptr().cast()), (line.len() * 2) as u32) })
}

/// Starts the player on its own, so it carries on when the window closes.
pub fn start_player() -> Result<()> {
    const DETACHED_PROCESS: u32 = 8;
    let mut c = Command::new(std::env::current_exe()?);
    c.arg("--player").creation_flags(DETACHED_PROCESS).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.spawn().map(|_| ())
}

/// Resizes a picture to `n` by `n`. Colours come back multiplied by their opacity, which keeps
/// see-through pixels from darkening the edges.
fn resize(im: &RgbaImage, n: usize) -> Vec<[f32; 4]> {
    let px = im.pixels().flat_map(|p| {
        let a = p[3] as f32 / 255.0;
        [p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a]
    });
    let im: ImageBuffer<Rgba<f32>, Vec<f32>> = ImageBuffer::from_raw(im.width(), im.height(), px.collect()).expect("the same size");
    let im = imageops::resize(&im, n as u32, n as u32, imageops::FilterType::CatmullRom);
    im.pixels().map(|p| [0, 1, 2, 3].map(|c| p[c].clamp(0.0, p[3].clamp(0.0, 1.0)))).collect()
}

/// A picture as Windows draws it: blue, green, red, opacity.
pub fn bgra(im: &RgbaImage, n: usize) -> Vec<u8> {
    resize(im, n).iter().flat_map(|p| [p[2], p[1], p[0], p[3]].map(|v| (v * 255.0 + 0.5) as u8)).collect()
}
