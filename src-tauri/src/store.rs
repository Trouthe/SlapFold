//! The list of folders Slapfold has changed, and the files it keeps for each one.

use crate::folder::{self, Before};
use crate::look::{Kind, Look, Shape};
use crate::system;
use image::{ImageFormat, RgbaImage};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Big enough for the largest desktop icon on a sharp screen.
const LAYER: usize = 256;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub path: PathBuf,
    pub look: Look,
    /// Frames per second, for foil that moves.
    pub fps: Option<u32>,
    pub before: Before,
    pub stamp: Option<String>,
    /// When a wiped sticker was last put back by itself, in seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mended: Option<u64>,
}

impl Entry {
    /// Stickers only move on the desktop. Anywhere else the same foil stands still.
    pub fn moves(&self) -> bool {
        self.fps.is_some() && self.path.parent().is_some_and(|p| Some(p) == system::desktop().as_deref())
    }

    /// Something took the sticker off its folder.
    fn lost(&self) -> bool {
        self.path.is_dir() && !folder::has_icon(&self.path)
    }

    /// Not put back by itself within the last day.
    fn calm(&self) -> bool {
        const DAY: u64 = 24 * 60 * 60;
        self.mended.is_none_or(|t| now().as_secs().abs_diff(t) > DAY)
    }

    /// Gone again so soon that someone may have meant it. The folder stays plain, so nothing moves on it either.
    pub fn off(&self) -> bool {
        !self.calm() && self.lost()
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct List {
    pub folders: Vec<Entry>,
    /// The look used last, and its frames per second if it moved.
    #[serde(default)]
    pub last: Option<(Look, Option<u32>)>,
    /// Start the desktop player again after a restart.
    #[serde(default = "yes")]
    pub at_login: bool,
}

fn yes() -> bool {
    true
}

pub struct Store {
    pub dir: PathBuf,
    pub list: List,
    /// Held while the list is being changed.
    _turn: Option<fs::File>,
}

/// Waits for `folders.lock`. The system lets go of it by itself, even if the program crashes.
fn take_turn(dir: &Path, wait: impl Fn(&fs::File) -> std::io::Result<()>) -> std::io::Result<fs::File> {
    fs::create_dir_all(dir)?;
    let f = fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("folders.lock"))?;
    wait(&f)?;
    Ok(f)
}

fn now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("SLAPFOLD_DATA") {
        return d.into();
    }
    system::data()
}

pub fn png(im: &RgbaImage) -> Vec<u8> {
    let mut b = Cursor::new(Vec::new());
    im.write_to(&mut b, ImageFormat::Png).expect("writing to memory can't fail");
    b.into_inner()
}

impl Store {
    /// Opens the list to read it.
    pub fn open() -> Result<Store, String> {
        let dir = dir();
        let list = match fs::read(dir.join("folders.json")) {
            // A list that can't be read is an error, never an empty list: saving over it would lose every Undo.
            Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("The list of folders is damaged: {e}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => List { at_login: true, ..Default::default() },
            Err(e) => return Err(e.to_string()),
        };
        Ok(Store { dir, list, _turn: None })
    }

    /// Opens the list to change it. Nobody else can until this is dropped: the app and the player are
    /// separate programs, and two changes at once could each save a list that is missing the other's.
    pub fn edit() -> Result<Store, String> {
        let turn = take_turn(&dir(), |f| f.lock()).map_err(|e| format!("The list of folders can't be changed: {e}"))?;
        Ok(Store { _turn: Some(turn), ..Store::open()? })
    }

    /// Puts wiped stickers back by themselves. Returns how many came back.
    pub fn mend(which: impl Fn(&Entry) -> bool) -> usize {
        if Store::open().map_or(true, |s| s.wiped(&which).is_empty()) {
            return 0;
        }
        // If someone is busy with the list, the next look is soon enough.
        let Ok(turn) = take_turn(&dir(), |f| f.try_lock().map_err(Into::into)) else { return 0 };
        Store::open().map_or(0, |s| Store { _turn: Some(turn), ..s }.put_wiped_back(which))
    }

    /// Stickers that something removed, such as a clean-up tool. One that goes twice within a day may
    /// well be unwanted, so it isn't counted again until someone asks for it.
    fn wiped(&self, which: impl Fn(&Entry) -> bool) -> Vec<String> {
        self.list.folders.iter().filter(|e| which(e) && e.calm() && e.lost()).map(|e| e.id.clone()).collect()
    }

    fn put_wiped_back(&mut self, which: impl Fn(&Entry) -> bool) -> usize {
        let mut back = 0;
        for id in self.wiped(which) {
            back += self.again(&id).is_ok() as usize;
            if let Some(e) = self.list.folders.iter_mut().find(|e| e.id == id) {
                e.mended = Some(now().as_secs());
            }
            let _ = self.save();
        }
        back
    }

    pub fn save(&self) -> Result<(), String> {
        let write = || {
            fs::create_dir_all(&self.dir)?;
            let new = self.dir.join("folders.json.new");
            fs::write(&new, serde_json::to_vec_pretty(&self.list)?)?;
            fs::rename(new, self.dir.join("folders.json"))
        };
        write().map_err(|e: std::io::Error| format!("The list of folders couldn't be saved: {e}"))
    }

    pub fn files(&self, id: &str) -> PathBuf {
        self.dir.join("icons").join(id)
    }

    /// Puts an icon on a folder and remembers how to undo it.
    pub fn put(&mut self, path: &Path, icon: &RgbaImage, look: &Look, shape: Option<&Shape>, fps: Option<u32>) -> Result<(), String> {
        let path = system::real(path).ok_or("This folder can't be found.")?;
        folder::check(&path)?;
        let id = format!("{:x}", now().as_nanos());
        let files = self.files(&id);
        let fail = |e: std::io::Error| format!("The icon couldn't be saved: {e}");
        fs::create_dir_all(&files).map_err(fail)?;
        let bytes = png(icon);
        fs::write(files.join("icon.png"), &bytes).map_err(fail)?;
        let fps = fps.filter(|_| look.kind == Kind::Foil).and_then(|f| shape.map(|s| (f, s)));
        if let Some((_, s)) = fps {
            let l = s.resized(LAYER).layers(look);
            for (name, im) in [("under", &l.under), ("mask", &l.mask), ("over", &l.over)] {
                fs::write(files.join(name).with_extension("png"), png(im)).map_err(fail)?;
            }
        }

        // If our own icon is still on it, keep the original to go back to rather than our last one.
        let ours = self.list.folders.iter().position(|e| e.path == path);
        let still_ours = ours.is_some_and(|i| folder::stamp(&path).is_none() || folder::stamp(&path) == self.list.folders[i].stamp);
        let before = if let Some(i) = ours.filter(|_| still_ours) {
            let mut b = self.list.folders[i].before.clone();
            folder::replace(&path, &bytes, &files)?;
            if let Some(old) = &b.icon {
                let to = files.join("before");
                fs::copy(old, &to).map_err(fail)?;
                b.icon = Some(to);
            }
            b
        } else {
            let mut b = folder::set(&path, &bytes, &files)?;
            if let Some(i) = ours {
                b.git = b.git.or(self.list.folders[i].before.git.clone());
            }
            b
        };
        let old = ours.map(|i| self.list.folders.remove(i));
        let stamp = folder::stamp(&path);
        self.list.last = Some((look.clone(), fps.as_ref().map(|f| f.0)));
        self.list.folders.insert(0, Entry { id, path, look: look.clone(), fps: fps.map(|f| f.0), before, stamp, mended: None });
        self.save()?;
        if let Some(old) = old {
            let _ = fs::remove_dir_all(self.files(&old.id));
        }
        Ok(())
    }

    pub fn undo(&mut self, id: &str) -> Result<(), String> {
        let i = self.list.folders.iter().position(|e| e.id == id).ok_or("This folder isn't on the list.")?;
        let e = &self.list.folders[i];
        // Another folder in the same Git project may still need the ignore line, so hand it over.
        let project = e.before.git.as_deref().and_then(|exclude| exclude.ancestors().nth(3));
        let heir = project.and_then(|p| self.list.folders.iter().position(|o| o.id != id && o.path.starts_with(p)));
        folder::undo(&e.path, &e.before, e.stamp.as_deref(), heir.is_some())?;
        if let Some(j) = heir {
            self.list.folders[j].before.git = self.list.folders[i].before.git.clone();
        }
        let gone = self.list.folders.remove(i);
        self.save()?;
        let _ = fs::remove_dir_all(self.files(&gone.id));
        Ok(())
    }

    /// Puts our icon back on a folder that lost it.
    pub fn again(&mut self, id: &str) -> Result<(), String> {
        let files = self.files(id);
        let e = self.list.folders.iter_mut().find(|e| e.id == id).ok_or("This folder isn't on the list.")?;
        let bytes = fs::read(files.join("icon.png")).map_err(|_| "The saved icon is missing.")?;
        folder::replace(&e.path, &bytes, &files)?;
        (e.stamp, e.mended) = (folder::stamp(&e.path), None);
        self.save()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{named, Studio};

    #[test]
    fn changing_a_sticker_twice_still_undoes_to_the_start() {
        let d = std::env::temp_dir().join(format!("slapfold-store-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let folder = d.join("Taxes");
        fs::create_dir_all(&folder).unwrap();
        let mut s = Store { dir: d.join("data"), list: List::default(), _turn: None };
        let mut studio = Studio::default();
        studio.open(include_bytes!("../icons/128x128.png")).unwrap();
        for (look, fps) in [("sticker", None), ("foil", Some(24)), ("sticker", Some(24))] {
            let look = named(look).unwrap();
            let icon = studio.paint(&look, 256, 0.0).unwrap();
            studio.paint(&look, crate::look::FULL, 0.0).unwrap();
            s.put(&folder, &icon, &look, studio.shape(), fps).unwrap();
            assert_eq!(s.list.folders.len(), 1);
            assert_eq!(s.list.folders[0].fps, fps.filter(|_| look.kind == Kind::Foil));
            assert_eq!(fs::read_dir(s.dir.join("icons")).unwrap().count(), 1);
        }
        s.undo(&s.list.folders[0].id.clone()).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        assert_eq!(fs::read_dir(s.dir.join("icons")).unwrap().count(), 0);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_wiped_sticker_comes_back_once() {
        let d = std::env::temp_dir().join(format!("slapfold-wiped-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let folder = d.join("Taxes");
        fs::create_dir_all(&folder).unwrap();
        let mut s = Store { dir: d.join("data"), list: List::default(), _turn: None };
        let mut studio = Studio::default();
        studio.open(include_bytes!("../icons/128x128.png")).unwrap();
        let look = named("sticker").unwrap();
        let icon = studio.paint(&look, 256, 0.0).unwrap();
        s.put(&folder, &icon, &look, None, None).unwrap();
        let path = s.list.folders[0].path.clone();
        let wipe = || fs::read_dir(&folder).unwrap().for_each(|f| fs::remove_file(f.unwrap().path()).unwrap());

        assert_eq!(s.put_wiped_back(|_| true), 0);
        wipe();
        assert_eq!(s.put_wiped_back(|_| false), 0);
        assert_eq!(s.put_wiped_back(|_| true), 1);
        assert!(folder::has_icon(&path));
        // Gone again so soon: someone may have meant it.
        assert!(!s.list.folders[0].off());
        wipe();
        assert_eq!(s.put_wiped_back(|_| true), 0);
        assert!(s.list.folders[0].off());
        assert!(!folder::has_icon(&path));
        // Asking for it starts afresh, and so does waiting for a day.
        s.again(&s.list.folders[0].id.clone()).unwrap();
        wipe();
        assert_eq!(s.put_wiped_back(|_| true), 1);
        s.list.folders[0].mended = Some(now().as_secs() - 25 * 60 * 60);
        wipe();
        assert_eq!(s.put_wiped_back(|_| true), 1);
        s.undo(&s.list.folders[0].id.clone()).unwrap();
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_one_change_at_a_time() {
        let d = std::env::temp_dir().join(format!("slapfold-turn-{}", std::process::id()));
        let first = take_turn(&d, |f| f.lock()).unwrap();
        let hurry = || take_turn(&d, |f| f.try_lock().map_err(Into::into));
        assert!(hurry().is_err());
        drop(first);
        // Another test may be starting a program right now, which holds on to a copy for a moment.
        assert!((0..50).any(|_| hurry().inspect_err(|_| std::thread::sleep(Duration::from_millis(20))).is_ok()));
        fs::remove_dir_all(d).unwrap();
    }
}
