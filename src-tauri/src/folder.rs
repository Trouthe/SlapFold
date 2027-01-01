//! Puts icons on Mac folders and takes them off again.
//!
//! A custom icon is a hidden file called `Icon` plus a carriage return, and one flag on the folder.
//! Never ask Finder to `update` a folder through AppleScript afterwards: it wipes the icon.

use objc2::rc::autoreleasepool;
use objc2::AllocAnyThread;
use objc2_app_kit::{NSImage, NSWorkspace, NSWorkspaceIconCreationOptions};
use objc2_foundation::{NSData, NSString};
use serde::{Deserialize, Serialize};
use std::ffi::CString;
use std::fs;
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const FILE: &str = "Icon\r";
const INFO: &std::ffi::CStr = c"com.apple.FinderInfo";
/// The carriage return sits in brackets because Git trims one at the end of a line.
const IGNORE: &[u8] = b"Icon[\r]";

/// What a folder looked like before, so Undo can put it back exactly.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Before {
    /// A copy of the icon the folder already had.
    pub icon: Option<PathBuf>,
    /// The Git file that was told to skip the icon.
    pub git: Option<PathBuf>,
}

fn info(folder: &Path) -> [u8; 32] {
    let mut b = [0u8; 32];
    if let Ok(p) = CString::new(folder.as_os_str().as_bytes()) {
        unsafe { libc::getxattr(p.as_ptr(), INFO.as_ptr(), b.as_mut_ptr().cast(), 32, 0, 0) };
    }
    b
}

pub fn has_icon(folder: &Path) -> bool {
    info(folder)[8] & 4 != 0 && folder.join(FILE).exists()
}

/// Changes whenever the icon file does, so an icon someone else set is never mistaken for ours.
pub fn stamp(folder: &Path) -> Option<String> {
    let m = fs::metadata(folder.join(FILE)).ok()?;
    Some(format!("{}-{}-{}", m.ino(), m.mtime(), m.mtime_nsec()))
}

pub fn check(folder: &Path) -> Result<(), String> {
    let m = fs::metadata(folder).map_err(|_| "This folder can't be found.")?;
    if !m.is_dir() {
        return Err("This is a file, not a folder.".into());
    }
    if NSWorkspace::sharedWorkspace().isFilePackageAtPath(&text(folder)) {
        return Err("This is an app or a package, not a folder.".into());
    }
    let p = CString::new(folder.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    if folder.parent().is_none() || unsafe { libc::access(p.as_ptr(), libc::W_OK) } != 0 {
        return Err("macOS doesn't let you change this folder.".into());
    }
    Ok(())
}

fn text(p: &Path) -> objc2::rc::Retained<NSString> {
    NSString::from_str(&p.to_string_lossy())
}

fn put(folder: &Path, png: Option<&[u8]>) -> bool {
    // macOS mixes icons up when two are set at the same moment, so everything here takes turns,
    // down to letting go of the picture.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    autoreleasepool(|_| {
        let image = match png {
            Some(b) => match NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(b)) {
                Some(i) => Some(i),
                None => return false,
            },
            None => None,
        };
        // Now and then macOS gives up halfway and leaves a blank icon behind. Asking again works.
        (0..3).any(|n| {
            std::thread::sleep(Duration::from_millis(n * 40));
            let done = NSWorkspace::sharedWorkspace().setIcon_forFile_options(
                image.as_deref(),
                &text(folder),
                NSWorkspaceIconCreationOptions(0),
            );
            done && has_icon(folder) == png.is_some()
        })
    })
}

/// Keeps a copy of any icon that is already there, then sets the new one.
pub fn set(folder: &Path, png: &[u8], keep: &Path) -> Result<Before, String> {
    check(folder)?;
    let mut before = Before::default();
    if has_icon(folder) {
        fs::copy(folder.join(FILE), keep).map_err(|e| format!("The old icon couldn't be saved first: {e}"))?;
        before.icon = Some(keep.into());
    }
    if let Err(e) = replace(folder, png) {
        // Leave the folder the way it was, not with half an icon.
        put(folder, None);
        if let Some(old) = &before.icon {
            let _ = bring_back(folder, old);
        }
        return Err(e);
    }
    before.git = skip_in_git(folder);
    Ok(before)
}

pub fn replace(folder: &Path, png: &[u8]) -> Result<(), String> {
    check(folder)?;
    if put(folder, Some(png)) && has_icon(folder) {
        Ok(())
    } else {
        Err("macOS didn't accept the icon for this folder.".into())
    }
}

/// Takes our icon off and brings the old one back. An icon that isn't ours is left alone.
pub fn undo(folder: &Path, before: &Before, ours: Option<&str>, git_shared: bool) -> Result<(), String> {
    if folder.is_dir() {
        let now = has_icon(folder).then(|| stamp(folder)).flatten();
        if now.is_none() || now.as_deref() == ours {
            check(folder)?;
            if now.is_some() && (!put(folder, None) || has_icon(folder)) {
                return Err("macOS didn't let the icon be removed.".into());
            }
            if let Some(old) = &before.icon {
                bring_back(folder, old).map_err(|e| format!("The old icon couldn't be put back: {e}"))?;
            }
        }
    }
    if let Some(file) = before.git.as_ref().filter(|_| !git_shared) {
        stop_skipping(file);
    }
    Ok(())
}

fn bring_back(folder: &Path, old: &Path) -> std::io::Result<()> {
    // Copying keeps the picture, which lives in the file's resource fork.
    fs::copy(old, folder.join(FILE))?;
    let mut b = info(folder);
    b[8] |= 4;
    let p = CString::new(folder.as_os_str().as_bytes())?;
    if unsafe { libc::setxattr(p.as_ptr(), INFO.as_ptr(), b.as_ptr().cast(), 32, 0, 0) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    #[allow(deprecated)]
    NSWorkspace::sharedWorkspace().noteFileSystemChanged_(&text(folder));
    Ok(())
}

/// Finds the private ignore file of the Git project a folder is in, if there is one.
fn git_file(folder: &Path) -> Option<PathBuf> {
    let dot = folder.ancestors().map(|p| p.join(".git")).find(|p| p.exists())?;
    if dot.is_dir() {
        return dot.join("HEAD").exists().then(|| dot.join("info/exclude"));
    }
    let link = fs::read_to_string(&dot).ok()?;
    let real = dot.parent()?.join(link.strip_prefix("gitdir:")?.trim());
    let shared = fs::read_to_string(real.join("commondir")).map(|c| real.join(c.trim())).unwrap_or(real);
    Some(shared.join("info/exclude"))
}

fn skip_in_git(folder: &Path) -> Option<PathBuf> {
    let file = git_file(folder)?;
    let mut b = fs::read(&file).unwrap_or_default();
    if b.split(|c| *c == b'\n').any(|l| l == IGNORE) {
        return None;
    }
    if !b.is_empty() && !b.ends_with(b"\n") {
        b.push(b'\n');
    }
    b.extend_from_slice(IGNORE);
    b.push(b'\n');
    fs::create_dir_all(file.parent()?).ok()?;
    fs::write(&file, b).ok()?;
    Some(file)
}

fn stop_skipping(file: &Path) {
    let Ok(b) = fs::read(file) else { return };
    let keep: Vec<&[u8]> = b.split_inclusive(|c| *c == b'\n').filter(|l| l.strip_suffix(b"\n").unwrap_or(l) != IGNORE).collect();
    let _ = fs::write(file, keep.concat());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("slapfold-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("My “földer” 📁")).unwrap();
        d
    }

    fn png(r: u8) -> Vec<u8> {
        let mut b = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(256, 256, image::Rgba([r, 80, 90, 255])).write_to(&mut b, image::ImageFormat::Png).unwrap();
        b.into_inner()
    }

    #[test]
    fn undo_leaves_no_trace() {
        let d = temp("plain");
        let f = d.join("My “földer” 📁");
        let before = set(&f, &png(200), &d.join("old")).unwrap();
        assert!(has_icon(&f) && before.icon.is_none());
        undo(&f, &before, stamp(&f).as_deref(), false).unwrap();
        assert!(!has_icon(&f));
        assert_eq!(fs::read_dir(&f).unwrap().count(), 0);
        assert_eq!(info(&f), [0; 32]);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn undo_brings_back_an_older_icon() {
        let d = temp("older");
        let f = d.join("My “földer” 📁");
        assert!(put(&f, Some(&png(10))));
        let fork = |f: &Path| fs::read(f.join(FILE).join("..namedfork/rsrc")).unwrap();
        let first = fork(&f);
        let before = set(&f, &png(200), &d.join("old")).unwrap();
        assert_ne!(fork(&f), first);
        undo(&f, &before, stamp(&f).as_deref(), false).unwrap();
        assert!(has_icon(&f));
        assert_eq!(fork(&f), first);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn undo_leaves_someone_elses_icon_alone() {
        let d = temp("theirs");
        let f = d.join("My “földer” 📁");
        let before = set(&f, &png(200), &d.join("old")).unwrap();
        let ours = stamp(&f);
        put(&f, None);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(put(&f, Some(&png(30))));
        undo(&f, &before, ours.as_deref(), false).unwrap();
        assert!(has_icon(&f));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_git_project_stays_clean() {
        let d = temp("git");
        let f = d.join("My “földer” 📁");
        let git = |a: &[&str]| String::from_utf8(Command::new("git").arg("-C").arg(&f).args(a).output().unwrap().stdout).unwrap();
        git(&["init", "-q"]);
        let file = f.join(".git/info/exclude");
        let first = fs::read(&file).unwrap_or_default();
        let before = set(&f, &png(200), &d.join("old")).unwrap();
        assert_eq!(git(&["status", "--porcelain"]), "");
        undo(&f, &before, stamp(&f).as_deref(), false).unwrap();
        assert_eq!(fs::read(&file).unwrap_or_default(), first);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_failed_icon_leaves_the_folder_as_it_was() {
        let d = temp("failed");
        let f = d.join("My “földer” 📁");
        assert!(set(&f, b"not a picture", &d.join("old")).is_err());
        assert_eq!(fs::read_dir(&f).unwrap().count(), 0);
        assert!(put(&f, Some(&png(10))));
        let fork = || fs::read(f.join(FILE).join("..namedfork/rsrc")).unwrap();
        let first = fork();
        assert!(set(&f, b"not a picture", &d.join("old")).is_err());
        assert!(has_icon(&f));
        assert_eq!(fork(), first);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn says_no_clearly() {
        assert!(check(Path::new("/")).is_err());
        assert!(check(Path::new("/System/Library")).is_err());
        assert!(check(Path::new("/System/Applications/Notes.app")).unwrap_err().contains("app"));
        assert!(check(Path::new("/nope/nothing")).unwrap_err().contains("found"));
    }
}
