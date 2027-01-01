//! Puts icons on Linux folders and takes them off again.
//!
//! There are two ways to do it, and every file manager knows only one. GNOME Files, Nemo, Caja and
//! Thunar keep a note about the folder in a list of their own, which `gio` can change. KDE and LXQt
//! read a hidden file called `.directory`. Slapfold does both, so a sticker shows up everywhere.

use super::{ask, link, on};
use crate::git;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const FILE: &str = ".directory";
const IGNORE: &[u8] = b".directory";
const SECTION: &[u8] = b"[Desktop Entry]";
/// Thunar has its own name for the note, and wants a path in it instead of a link.
const NOTES: [&str; 2] = ["metadata::custom-icon", "metadata::thunar-custom-icon-name"];

/// What a folder looked like before, so Undo can put it back exactly.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Before {
    /// A copy of the `.directory` file the folder already had.
    pub icon: Option<PathBuf>,
    /// The Git file that was told to skip the icon.
    pub git: Option<PathBuf>,
    /// What the notes said.
    #[serde(default)]
    pub notes: [Option<String>; 2],
}

// ---------------------------------------------------------------- the notes

fn notes(folder: &Path) -> [Option<String>; 2] {
    let said = ask("gio", &["info".as_ref(), "-a".as_ref(), NOTES.join(",").as_ref(), folder.as_os_str()]).unwrap_or_default();
    NOTES.map(|n| said.lines().find_map(|l| l.trim_start().strip_prefix(n)?.strip_prefix(": ")).map(String::from))
}

fn note(folder: &Path, name: &str, value: Option<&str>) -> bool {
    let (kind, value) = (if value.is_some() { "string" } else { "unset" }, value.unwrap_or_default());
    let args = ["set".as_ref(), "-t".as_ref(), kind.as_ref(), folder.as_os_str(), name.as_ref(), value.as_ref()];
    ask("gio", &args[..if kind == "unset" { 5 } else { 6 }]).is_some()
}

fn notes_for(icon: &Path) -> [String; 2] {
    [link(icon), icon.to_string_lossy().into_owned()]
}

// ---------------------------------------------------------------- the file

/// The lines of a file, each with its ending.
fn lines(b: &[u8]) -> Vec<&[u8]> {
    b.split_inclusive(|c| *c == b'\n').collect()
}

fn is_icon(line: &[u8]) -> bool {
    line.strip_prefix(b"Icon").is_some_and(|l| l.trim_ascii_start().starts_with(b"="))
}

/// Where the part about the folder itself begins and ends.
fn part(l: &[&[u8]]) -> Option<(usize, usize)> {
    let a = l.iter().position(|l| l.trim_ascii() == SECTION)? + 1;
    Some((a, l[a..].iter().position(|l| l.trim_ascii().starts_with(b"[")).map_or(l.len(), |n| a + n)))
}

fn icon_in(b: &[u8]) -> Option<Vec<u8>> {
    let l = lines(b);
    let (a, z) = part(&l)?;
    let line = l[a..z].iter().find(|l| is_icon(l))?;
    Some(line.splitn(2, |c| *c == b'=').nth(1)?.trim_ascii().to_vec()).filter(|v| !v.is_empty())
}

/// The same file with another icon in it, or none. Everything else stays as it is.
fn with_icon(b: &[u8], icon: Option<&[u8]>) -> Vec<u8> {
    let line = icon.map(|i| [b"Icon=", i, b"\n"].concat());
    let mut l = lines(b);
    let Some((a, z)) = part(&l) else {
        let Some(line) = line else { return b.to_vec() };
        let gap: &[u8] = if b.is_empty() || b.ends_with(b"\n") { b"" } else { b"\n" };
        return [b, gap, SECTION, b"\n", &line].concat();
    };
    let at = l[a..z].iter().position(|l| is_icon(l)).map_or(a, |n| a + n);
    let mut n = 0;
    l.retain(|l| {
        n += 1;
        !(a < n && n <= z && is_icon(l))
    });
    if let Some(line) = &line {
        l.insert(at, line);
    }
    l.concat()
}

/// True if nothing is left that is worth keeping.
fn blank(b: &[u8]) -> bool {
    lines(b).iter().all(|l| l.trim_ascii().is_empty() || l.trim_ascii() == SECTION)
}

/// The path as it is written in `.directory`.
fn written(icon: &Path) -> Vec<u8> {
    icon.to_string_lossy().replace('\\', r"\\").into_bytes()
}

// ---------------------------------------------------------------- both together

/// KDE and LXQt look at the file, all the others at the notes.
fn by_file() -> bool {
    on(&["KDE", "LXQt"])
}

/// The icon's path. Every sticker has its own file, so this also tells ours from someone else's.
pub fn stamp(folder: &Path) -> Option<String> {
    let file = || String::from_utf8(icon_in(&fs::read(folder.join(FILE)).ok()?)?).ok();
    let note = || notes(folder)[0].as_deref().map(unlink);
    if by_file() { file().or_else(note) } else { note().or_else(file) }
}

/// Left over from a sticker that was replaced in another way since. Nobody wants that one back.
fn left_over(icon: &str) -> bool {
    Path::new(&unlink(icon)).starts_with(crate::store::dir().join("icons"))
}

/// A link turned back into a path.
fn unlink(s: &str) -> String {
    let Some(b) = s.strip_prefix("file://").map(str::as_bytes) else { return s.into() };
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let code = b.get(i + 1..i + 3).filter(|_| b[i] == b'%').and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).replace('\\', r"\\")
}

/// True if the sticker shows, which takes both: a clean-up tool may have removed only one of them.
pub fn has_icon(folder: &Path) -> bool {
    fs::read(folder.join(FILE)).is_ok_and(|b| icon_in(&b).is_some()) && (by_file() || notes(folder)[0].is_some())
}

pub fn check(folder: &Path) -> Result<(), String> {
    let m = fs::metadata(folder).map_err(|_| "This folder can't be found.")?;
    if !m.is_dir() {
        return Err("This is a file, not a folder.".into());
    }
    let p = std::ffi::CString::new(folder.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    if folder.parent().is_none() || unsafe { libc::access(p.as_ptr(), libc::W_OK) } != 0 {
        return Err("You aren't allowed to change this folder.".into());
    }
    Ok(())
}

/// Thunar, the file manager of XFCE, learned to show folder icons in version 4.21.2.
fn can_show() -> Result<(), String> {
    let said = on(&["XFCE"]).then(|| ask("thunar", &["--version"])).flatten().unwrap_or_default();
    let number = said.split_whitespace().nth(1).unwrap_or_default();
    let v: Vec<u32> = number.split('.').filter_map(|n| n.parse().ok()).collect();
    if v.len() == 3 && v[..] < [4, 21, 2][..] {
        return Err(format!("Your file manager can't show folder icons yet. Thunar learned it in version 4.22, and yours is {number}."));
    }
    Ok(())
}

fn changed_at(folder: &Path) -> Option<SystemTime> {
    fs::metadata(folder).and_then(|m| m.modified()).ok()
}

/// Lets open windows know. Setting the folder's time counts as a change, even to what it already is.
/// Only KDE wants to see another time than `before`, and looks at whole seconds.
fn tell(folder: &Path, before: Option<SystemTime>) {
    let now = changed_at(folder);
    let time = if by_file() { now.max(before.map(|t| t + Duration::from_secs(1))) } else { now };
    if let (Some(time), Ok(f)) = (time, fs::File::open(folder)) {
        let _ = f.set_modified(time);
    }
    if on(&["KDE"]) {
        let list = format!("['{}']", link(folder));
        ask("gdbus", &["emit", "--session", "--object-path", "/", "--signal", "org.kde.KDirNotify.FilesChanged", &list]);
    }
}

/// Keeps a copy of any settings that are already there, then sets the new icon.
pub fn set(folder: &Path, png: &[u8], files: &Path) -> Result<Before, String> {
    check(folder)?;
    let mut before = Before { notes: notes(folder).map(|n| n.filter(|n| !left_over(n))), ..Default::default() };
    let mut old = fs::read(folder.join(FILE)).ok();
    if let Some(o) = old.take_if(|o| icon_in(o).is_some_and(|i| left_over(&String::from_utf8_lossy(&i)))) {
        old = Some(with_icon(&o, None)).filter(|o| !blank(o));
    }
    if let Some(old) = old {
        let keep = files.join("before");
        fs::write(&keep, old).map_err(|e| format!("The old icon couldn't be saved first: {e}"))?;
        before.icon = Some(keep);
    }
    if let Err(e) = replace(folder, png, files) {
        // Leave the folder the way it was, not with half an icon.
        let _ = take_off(folder, &before, &files.join("icon.png"));
        return Err(e);
    }
    before.git = git::skip(folder, IGNORE);
    Ok(before)
}

/// Points the folder at the picture that is saved in `files`.
pub fn replace(folder: &Path, png: &[u8], files: &Path) -> Result<(), String> {
    check(folder)?;
    can_show()?;
    image::load_from_memory(png).map_err(|e| format!("The icon couldn't be read: {e}"))?;
    let icon = files.join("icon.png");
    if fs::read(&icon).ok().as_deref() != Some(png) {
        fs::write(&icon, png).map_err(|e| format!("The icon couldn't be saved: {e}"))?;
    }
    let (file, time) = (folder.join(FILE), changed_at(folder));
    let old = fs::read(&file).unwrap_or_default();
    fs::write(&file, with_icon(&old, Some(&written(&icon)))).map_err(|e| format!("The icon couldn't be set: {e}"))?;
    let mut noted = true;
    for (name, value) in NOTES.iter().zip(notes_for(&icon)) {
        noted &= note(folder, name, Some(&value));
    }
    if !noted && !by_file() {
        return Err("Your desktop didn't accept the icon. It needs two small packages: glib (for “gio”) and gvfs.".into());
    }
    tell(folder, time);
    Ok(())
}

/// Takes our icon off and brings the old one back. An icon that isn't ours is left alone.
pub fn undo(folder: &Path, before: &Before, ours: Option<&str>, git_shared: bool) -> Result<(), String> {
    if let Some(ours) = ours.filter(|_| folder.is_dir()) {
        check(folder)?;
        take_off(folder, before, Path::new(&ours.replace(r"\\", "\\"))).map_err(|e| format!("The old icon couldn't be put back: {e}"))?;
    }
    if let Some(file) = before.git.as_ref().filter(|_| !git_shared) {
        git::stop_skipping(file, IGNORE);
    }
    Ok(())
}

fn take_off(folder: &Path, before: &Before, icon: &Path) -> io::Result<()> {
    let time = changed_at(folder);
    for (i, (now, ours)) in notes(folder).iter().zip(notes_for(icon)).enumerate() {
        if now.as_deref() == Some(&ours) && !note(folder, NOTES[i], before.notes[i].as_deref()) {
            return Err(io::Error::other("gio said no"));
        }
    }
    let file = folder.join(FILE);
    let now = fs::read(&file).unwrap_or_default();
    if icon_in(&now) == Some(written(icon)) {
        let old = before.icon.as_ref().and_then(|p| fs::read(p).ok());
        let base = old.clone().unwrap_or_default();
        // If nothing else has changed since, the old file goes back exactly.
        let same = now == with_icon(&base, Some(&written(icon)));
        let new = if same { base } else { with_icon(&now, icon_in(&base).as_deref()) };
        if old.is_none() && blank(&new) {
            fs::remove_file(&file)?;
        } else {
            fs::write(&file, new)?;
        }
    }
    tell(folder, time);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn temp(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let d = std::env::temp_dir().join(format!("slapfold-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (f, files) = (d.join("My “földer” 📁"), d.join("saved 100% 名前"));
        fs::create_dir_all(&f).unwrap();
        fs::create_dir_all(&files).unwrap();
        (d, f, files)
    }

    fn png(r: u8) -> Vec<u8> {
        crate::store::png(&image::RgbaImage::from_pixel(256, 256, image::Rgba([r, 80, 90, 255])))
    }

    fn put(f: &Path, files: &Path) -> Before {
        set(f, &png(200), files).unwrap()
    }

    #[test]
    fn undo_leaves_no_trace() {
        let (d, f, files) = temp("plain");
        let before = put(&f, &files);
        assert!(has_icon(&f) && before.icon.is_none());
        assert_eq!(stamp(&f).unwrap(), files.join("icon.png").to_string_lossy());
        undo(&f, &before, stamp(&f).as_deref(), false).unwrap();
        assert!(!has_icon(&f) && stamp(&f).is_none());
        assert_eq!(fs::read_dir(&f).unwrap().count(), 0);
        assert_eq!(notes(&f), [None, None]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn undo_brings_back_older_settings() {
        for old in [
            &b"[Desktop Entry]\nIcon=folder-music\nComment=caf\xe9\n\n[Dolphin]\nViewMode=1\n"[..],
            b"[Dolphin]\r\nIcon=not this one\r\nViewMode=1",
            b"[Desktop Entry]\n",
            b"",
        ] {
            let (d, f, files) = temp("older");
            fs::write(f.join(FILE), old).unwrap();
            let theirs = Some("file:///usr/share/pixmaps/x%20y.png");
            assert!(note(&f, NOTES[0], theirs));
            let before = put(&f, &files);
            assert_eq!(stamp(&f).unwrap(), files.join("icon.png").to_string_lossy());
            assert_eq!(icon_in(&fs::read(f.join(FILE)).unwrap()).unwrap(), written(&files.join("icon.png")));
            undo(&f, &before, stamp(&f).as_deref(), false).unwrap();
            assert_eq!(fs::read(f.join(FILE)).unwrap(), old);
            assert_eq!(notes(&f)[0].as_deref(), theirs);
            fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn undo_keeps_settings_added_later() {
        let (d, f, files) = temp("later");
        let before = put(&f, &files);
        let ours = stamp(&f);
        let now = fs::read(f.join(FILE)).unwrap();
        fs::write(f.join(FILE), [&now[..], b"\n[Dolphin]\nViewMode=1\n"].concat()).unwrap();
        undo(&f, &before, ours.as_deref(), false).unwrap();
        assert!(!has_icon(&f));
        assert!(fs::read_to_string(f.join(FILE)).unwrap().contains("ViewMode=1"));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn our_own_old_stickers_never_come_back() {
        let (d, f, files) = temp("ours");
        let gone = crate::store::dir().join("icons/123/icon.png");
        fs::write(f.join(FILE), with_icon(b"", Some(&written(&gone)))).unwrap();
        assert!(note(&f, NOTES[0], Some(&link(&gone))));
        let before = put(&f, &files);
        undo(&f, &before, stamp(&f).as_deref(), false).unwrap();
        assert_eq!(fs::read_dir(&f).unwrap().count(), 0);
        assert_eq!(notes(&f), [None, None]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn undo_leaves_someone_elses_icon_alone() {
        let (d, f, files) = temp("theirs");
        let before = put(&f, &files);
        let ours = stamp(&f);
        let (theirs, icon) = (b"[Desktop Entry]\nIcon=folder-music\n", Some("file:///usr/share/icons/theirs.png"));
        fs::write(f.join(FILE), theirs).unwrap();
        assert!(note(&f, NOTES[0], icon));
        undo(&f, &before, ours.as_deref(), false).unwrap();
        assert_eq!(fs::read(f.join(FILE)).unwrap(), theirs);
        assert_eq!(notes(&f), [icon.map(String::from), None]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_git_project_stays_clean() {
        let (d, f, files) = temp("git");
        let git = |a: &[&str]| String::from_utf8(Command::new("git").arg("-C").arg(&f).args(a).output().unwrap().stdout).unwrap();
        git(&["init", "-q"]);
        let file = f.join(".git/info/exclude");
        let first = fs::read(&file).unwrap_or_default();
        let before = put(&f, &files);
        assert_eq!(git(&["status", "--porcelain"]), "");
        undo(&f, &before, stamp(&f).as_deref(), false).unwrap();
        assert_eq!(fs::read(&file).unwrap_or_default(), first);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_icon_leaves_the_folder_as_it_was() {
        let (d, f, files) = temp("failed");
        assert!(set(&f, b"not a picture", &files).is_err());
        assert_eq!(fs::read_dir(&f).unwrap().count(), 0);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn says_no_clearly() {
        assert!(check(Path::new("/")).is_err());
        assert!(check(Path::new("/proc/1")).is_err());
        assert!(check(Path::new("/nope/nothing")).unwrap_err().contains("found"));
        assert!(check(Path::new("/etc/passwd")).unwrap_err().contains("file"));
    }
}
