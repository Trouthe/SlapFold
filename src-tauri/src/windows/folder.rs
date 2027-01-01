//! Puts icons on Windows folders and takes them off again.
//!
//! A custom icon is a line in a hidden file called `desktop.ini` that points at an `.ico` file.
//! Explorer remembers icons by file name, so every sticker gets a new one.

use super::wide;
use crate::frames::resize;
use crate::git;
use crate::store;
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::*;

const FILE: &str = "desktop.ini";
const IGNORE: &[u8] = b"desktop.ini";
const SECTION: &str = "[.ShellClassInfo]";
const KEYS: [&str; 3] = ["iconresource", "iconfile", "iconindex"];
/// Every size Explorer asks for at the usual screen scales.
const SIZES: [usize; 14] = [256, 192, 128, 96, 72, 64, 60, 48, 40, 32, 30, 24, 20, 16];

/// What a folder looked like before, so Undo can put it back exactly.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Before {
    /// A copy of the `desktop.ini` the folder already had.
    pub icon: Option<PathBuf>,
    /// The Git file that was told to skip the icon.
    pub git: Option<PathBuf>,
    /// The folder was already marked as one that has settings of its own.
    #[serde(default)]
    pub marked: bool,
}

/// The text of a `desktop.ini`, which can be stored in two ways.
struct Ini {
    text: String,
    wide: bool,
}

impl Ini {
    fn read(file: &Path) -> Option<Ini> {
        let b = fs::read(file).ok()?;
        Some(match b.strip_prefix(b"\xff\xfe") {
            Some(b) => {
                let b: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                Ini { text: String::from_utf16_lossy(&b), wide: true }
            }
            // One letter per byte, so writing it again gives the same bytes whatever language it is in.
            None => Ini { text: b.iter().map(|b| *b as char).collect(), wide: false },
        })
    }

    fn bytes(&self) -> Vec<u8> {
        if self.wide {
            return [0xFEFF].into_iter().chain(self.text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
        }
        self.text.chars().map(|c| c as u8).collect()
    }

    /// The lines about the icon.
    fn icon(&self) -> Vec<(&str, &str)> {
        let pair = |l: &'_ str| l.split_once('=').map(|(k, _)| k.trim().to_lowercase());
        let ours = self.text.lines().filter(|l| pair(l).is_some_and(|k| KEYS.contains(&k.as_str())));
        ours.filter_map(|l| l.split_once('=').map(|(k, v)| (k.trim(), v.trim()))).collect()
    }

    /// Everything that isn't about the icon.
    fn rest(&self) -> Vec<&str> {
        let is_icon = |l: &str| l.split_once('=').is_some_and(|(k, _)| KEYS.contains(&k.trim().to_lowercase().as_str()));
        self.text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case(SECTION) && !is_icon(l)).collect()
    }
}

fn path16(p: &Path) -> Vec<u16> {
    wide(p)
}

fn flags(p: &Path) -> Option<u32> {
    let a = unsafe { GetFileAttributesW(PCWSTR(path16(p).as_ptr())) };
    (a != INVALID_FILE_ATTRIBUTES).then_some(a)
}

fn set_flags(p: &Path, a: u32) {
    let _ = unsafe { SetFileAttributesW(PCWSTR(path16(p).as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(a)) };
}

fn marked(folder: &Path) -> bool {
    flags(folder).is_some_and(|a| a & FILE_ATTRIBUTE_READONLY.0 != 0)
}

/// Windows refuses to write over a hidden file, so it is uncovered first.
fn write(folder: &Path, b: &[u8]) -> std::io::Result<()> {
    let file = folder.join(FILE);
    if file.exists() {
        set_flags(&file, FILE_ATTRIBUTE_NORMAL.0);
    }
    fs::write(&file, b)?;
    set_flags(&file, FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0);
    Ok(())
}

/// Where the icon comes from. Every sticker has its own file, so this also tells ours from someone else's.
pub fn stamp(folder: &Path) -> Option<String> {
    let ini = Ini::read(&folder.join(FILE))?;
    let icon = ini.icon();
    let find = |name: &str| icon.iter().find(|(k, v)| k.eq_ignore_ascii_case(name) && !v.is_empty()).map(|(_, v)| v.to_string());
    find("IconResource").or_else(|| find("IconFile"))
}

pub fn has_icon(folder: &Path) -> bool {
    stamp(folder).is_some()
}

pub fn check(folder: &Path) -> Result<(), String> {
    let m = fs::metadata(folder).map_err(|_| "This folder can't be found.")?;
    if !m.is_dir() {
        return Err("This is a file, not a folder.".into());
    }
    if folder.parent().is_none() {
        return Err("This is a whole drive. Slapfold only changes folders.".into());
    }
    // Windows has no simple answer to "may I write here?", so try it with a file that removes itself.
    use std::os::windows::fs::OpenOptionsExt;
    let probe = folder.join(format!(".slapfold-{}", std::process::id()));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .access_mode(FILE_GENERIC_WRITE.0 | DELETE.0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
        .open(probe)
        .map(|_| ())
        .map_err(|_| "Windows doesn't let you change this folder.".into())
}

/// Packs a picture into an `.ico` file.
pub fn ico(im: &RgbaImage) -> Vec<u8> {
    let pictures: Vec<(usize, Vec<u8>)> = SIZES
        .iter()
        .map(|&n| {
            let px = resize(im, n).into_iter().flat_map(|p| {
                let k = 255.0 / p[3].max(1e-4);
                [p[0] * k, p[1] * k, p[2] * k, p[3] * 255.0].map(|v| (v + 0.5).clamp(0.0, 255.0) as u8)
            });
            (n, store::png(&RgbaImage::from_raw(n as u32, n as u32, px.collect()).expect("the same size")))
        })
        .collect();
    let mut b = vec![0, 0, 1, 0, pictures.len() as u8, 0];
    let mut at = 6 + 16 * pictures.len();
    for (n, png) in &pictures {
        // A size of 0 means 256.
        b.extend([*n as u8, *n as u8, 0, 0, 1, 0, 32, 0]);
        b.extend((png.len() as u32).to_le_bytes());
        b.extend((at as u32).to_le_bytes());
        at += png.len();
    }
    pictures.iter().for_each(|(_, png)| b.extend(png));
    b
}

fn tell_explorer(folder: &Path) {
    let p = path16(folder);
    unsafe { SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW | SHCNF_FLUSH, Some(p.as_ptr().cast()), None) };
}

/// Makes sure `desktop.ini` can hold the path. Windows writes it with the letters of one language only,
/// unless the file already says otherwise.
fn make_room(folder: &Path, icon: &Path) -> std::io::Result<()> {
    let file = folder.join(FILE);
    let old = fs::read(&file).ok();
    if icon.to_string_lossy().is_ascii() || old.as_ref().is_some_and(|b| b.starts_with(b"\xff\xfe")) {
        return Ok(());
    }
    let text = match old.as_deref() {
        None | Some([]) => format!("{SECTION}\r\n"),
        Some(b) => unsafe {
            let n = MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, None);
            let mut t = vec![0u16; n.max(0) as usize];
            MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), b, Some(&mut t));
            String::from_utf16_lossy(&t)
        },
    };
    write(folder, &Ini { text, wide: true }.bytes())
}

fn point_at(folder: &Path, icon: &Path) -> Result<(), String> {
    make_room(folder, icon).map_err(|e| format!("The icon couldn't be set: {e}"))?;
    let (mut file, path) = (path16(icon), path16(folder));
    let mut s = SHFOLDERCUSTOMSETTINGS {
        dwSize: size_of::<SHFOLDERCUSTOMSETTINGS>() as u32,
        dwMask: FCSM_ICONFILE,
        pszIconFile: PWSTR(file.as_mut_ptr()),
        ..Default::default()
    };
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let done = SHGetSetFolderCustomSettings(&mut s, PCWSTR(path.as_ptr()), FCS_FORCEWRITE);
        if com.is_ok() {
            CoUninitialize();
        }
        done.map_err(|e| format!("Windows didn't accept the icon for this folder: {}", e.message()))?;
    }
    tell_explorer(folder);
    Ok(())
}

/// Keeps a copy of any settings that are already there, then sets the new icon.
pub fn set(folder: &Path, png: &[u8], files: &Path) -> Result<Before, String> {
    check(folder)?;
    let mut before = Before { marked: marked(folder), ..Default::default() };
    if let Ok(old) = fs::read(folder.join(FILE)) {
        let keep = files.join("before");
        fs::write(&keep, old).map_err(|e| format!("The old icon couldn't be saved first: {e}"))?;
        before.icon = Some(keep);
    }
    if let Err(e) = replace(folder, png, files) {
        // Leave the folder the way it was, not with half an icon.
        let _ = take_off(folder, &before);
        return Err(e);
    }
    before.git = git::skip(folder, IGNORE);
    Ok(before)
}

/// Writes the `.ico` into `files` and points the folder at it.
pub fn replace(folder: &Path, png: &[u8], files: &Path) -> Result<(), String> {
    check(folder)?;
    let im = image::load_from_memory(png).map_err(|e| format!("The icon couldn't be read: {e}"))?.into_rgba8();
    let icon = files.join("folder.ico");
    fs::write(&icon, ico(&im)).map_err(|e| format!("The icon couldn't be saved: {e}"))?;
    point_at(folder, &icon)?;
    if has_icon(folder) {
        Ok(())
    } else {
        Err("Windows didn't accept the icon for this folder.".into())
    }
}

/// Takes our icon off and brings the old one back. An icon that isn't ours is left alone.
pub fn undo(folder: &Path, before: &Before, ours: Option<&str>, git_shared: bool) -> Result<(), String> {
    if folder.is_dir() {
        let now = stamp(folder);
        if now.is_none() || now.as_deref() == ours {
            check(folder)?;
            take_off(folder, before).map_err(|e| format!("The old icon couldn't be put back: {e}"))?;
        }
    }
    if let Some(file) = before.git.as_ref().filter(|_| !git_shared) {
        git::stop_skipping(file, IGNORE);
    }
    Ok(())
}

fn take_off(folder: &Path, before: &Before) -> std::io::Result<()> {
    let file = folder.join(FILE);
    let old = before.icon.as_ref().and_then(|p| Ini::read(p));
    let now = Ini::read(&file);
    match (&old, &now) {
        // Nothing else has changed since, so the old file goes back exactly.
        (Some(o), n) if n.as_ref().is_none_or(|n| n.rest() == o.rest()) => write(folder, &o.bytes())?,
        (None, Some(n)) if n.rest().is_empty() => {
            set_flags(&file, FILE_ATTRIBUTE_NORMAL.0);
            fs::remove_file(&file)?;
        }
        // Something else was added in the meantime, so only the lines about the icon are changed.
        (_, Some(n)) => {
            let back = old.iter().flat_map(|o| o.icon()).map(|(k, v)| format!("{k}={v}"));
            let mut lines: Vec<String> = n.rest().into_iter().map(String::from).collect();
            lines.splice(0..0, [SECTION.to_string()].into_iter().chain(back));
            write(folder, &Ini { text: lines.join("\r\n") + "\r\n", wide: n.wide }.bytes())?;
        }
        (None, None) | (Some(_), None) => {}
    }
    if !before.marked && !file.exists() {
        if let Some(a) = flags(folder) {
            set_flags(folder, a & !(FILE_ATTRIBUTE_READONLY.0 | FILE_ATTRIBUTE_SYSTEM.0));
        }
    }
    tell_explorer(folder);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn temp(name: &str) -> (PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("slapfold-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let f = d.join("My földer 📁");
        fs::create_dir_all(&f).unwrap();
        (d, f)
    }

    fn png(r: u8) -> Vec<u8> {
        store::png(&RgbaImage::from_pixel(256, 256, image::Rgba([r, 80, 90, 255])))
    }

    #[test]
    fn undo_leaves_no_trace() {
        let (d, f) = temp("plain");
        let first = flags(&f);
        let before = set(&f, &png(200), &d).unwrap();
        assert!(has_icon(&f) && before.icon.is_none());
        assert!(stamp(&f).unwrap().contains("folder.ico"));
        undo(&f, &before, stamp(&f).as_deref(), false).unwrap();
        assert_eq!(fs::read_dir(&f).unwrap().count(), 0);
        assert_eq!(flags(&f), first);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn undo_brings_back_older_settings() {
        for old in [&b"[.ShellClassInfo]\r\nIconResource=C:\\Windows\\System32\\shell32.dll,43\r\nInfoTip=caf\xe9\r\n"[..], b"[ViewState]\r\nMode=\r\n"] {
            let (d, f) = temp("older");
            write(&f, old).unwrap();
            let first = stamp(&f);
            let before = set(&f, &png(200), &d).unwrap();
            assert_ne!(stamp(&f), first);
            undo(&f, &before, stamp(&f).as_deref(), false).unwrap();
            assert_eq!(fs::read(f.join(FILE)).unwrap(), old);
            fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn undo_keeps_settings_added_later() {
        let (d, f) = temp("later");
        let before = set(&f, &png(200), &d).unwrap();
        let ours = stamp(&f);
        let mut ini = Ini::read(&f.join(FILE)).unwrap();
        ini.text += "[ViewState]\r\nFolderType=Pictures\r\n";
        write(&f, &ini.bytes()).unwrap();
        undo(&f, &before, ours.as_deref(), false).unwrap();
        assert!(!has_icon(&f));
        assert!(Ini::read(&f.join(FILE)).unwrap().text.contains("FolderType=Pictures"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn undo_leaves_someone_elses_icon_alone() {
        let (d, f) = temp("theirs");
        let before = set(&f, &png(200), &d).unwrap();
        let ours = stamp(&f);
        let theirs = b"[.ShellClassInfo]\r\nIconResource=C:\\Windows\\System32\\shell32.dll,43\r\n";
        write(&f, theirs).unwrap();
        undo(&f, &before, ours.as_deref(), false).unwrap();
        assert_eq!(fs::read(f.join(FILE)).unwrap(), theirs);
        fs::remove_dir_all(d).unwrap();
    }

    /// Someone's own name can be part of the path, in any language.
    #[test]
    fn icons_can_live_under_any_name() {
        let (d, f) = temp("name");
        let files = d.join("سامي 名前");
        fs::create_dir_all(&files).unwrap();
        set(&f, &png(200), &files).unwrap();
        assert!(stamp(&f).unwrap().contains("سامي 名前"), "{:?}", stamp(&f));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_git_project_stays_clean() {
        let (d, f) = temp("git");
        let git = |a: &[&str]| String::from_utf8(Command::new("git").arg("-C").arg(&f).args(a).output().unwrap().stdout).unwrap();
        git(&["init", "-q"]);
        let file = f.join(".git/info/exclude");
        let first = fs::read(&file).unwrap_or_default();
        let before = set(&f, &png(200), &d).unwrap();
        assert_eq!(git(&["status", "--porcelain"]), "");
        undo(&f, &before, stamp(&f).as_deref(), false).unwrap();
        assert_eq!(fs::read(&file).unwrap_or_default(), first);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_icon_leaves_the_folder_as_it_was() {
        let (d, f) = temp("failed");
        assert!(set(&f, b"not a picture", &d).is_err());
        assert_eq!(fs::read_dir(&f).unwrap().count(), 0);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn says_no_clearly() {
        assert!(check(Path::new("C:\\")).unwrap_err().contains("drive"));
        assert!(check(Path::new("C:\\nope\\nothing")).unwrap_err().contains("found"));
        assert!(check(Path::new("C:\\Windows\\explorer.exe")).unwrap_err().contains("file"));
    }

    #[test]
    fn the_icon_file_holds_every_size() {
        let b = ico(&RgbaImage::from_pixel(1024, 1024, image::Rgba([10, 20, 30, 255])));
        assert_eq!(b[4] as usize, SIZES.len());
        for (i, n) in SIZES.iter().enumerate() {
            let e = &b[6 + i * 16..22 + i * 16];
            let long = |i: usize| u32::from_le_bytes(e[i..i + 4].try_into().unwrap()) as usize;
            let im = image::load_from_memory(&b[long(12)..long(12) + long(8)]).unwrap().into_rgba8();
            assert_eq!((im.width() as usize, im.get_pixel(0, 0).0), (*n, [10, 20, 30, 255]));
        }
    }
}
