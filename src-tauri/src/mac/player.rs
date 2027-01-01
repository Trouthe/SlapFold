//! Plays moving foil over folders on the Mac desktop.
//!
//! Finder can't animate icons, so each moving folder gets a small see-through window that ignores
//! the mouse and sits just above the desktop icons. macOS steps through the frames by itself,
//! so this program does nothing between frames. Folders with the same foil share one set of frames.

use crate::foil::{Foil, LOOP};
use crate::store::{self, Entry, Store};
use block2::RcBlock;
use image::imageops::{self, FilterType};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_core_foundation::{CFData, CFDictionary, CFNumber, CFRetained, CFString, CGFloat, CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use objc2_foundation::*;
use objc2_io_surface::*;
use objc2_quartz_core::*;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::NonNull;
use std::rc::Rc;
use std::time::Instant;

/// Sent by the app whenever the list of folders changes.
pub const CHANGED: &str = "io.github.trouthe.slapfold.changed";
/// Sent by the player to a window that is already open, with a list of pictures.
const OPEN: &str = "io.github.trouthe.slapfold.open";
const COLS: usize = 16;

// ---------------------------------------------------------------- timers

fn later(secs: f64, f: impl FnOnce() + 'static) {
    let f = Cell::new(Some(f));
    every(secs, move || {
        if let Some(f) = f.take() {
            f()
        }
        false
    });
}

/// Runs `f` again and again until it returns false.
fn every(secs: f64, f: impl Fn() -> bool + 'static) -> Retained<NSTimer> {
    let b = RcBlock::new(move |t: NonNull<NSTimer>| {
        if !f() {
            unsafe { t.as_ref() }.invalidate();
        }
    });
    let t = unsafe { NSTimer::timerWithTimeInterval_repeats_block(secs, true, &b) };
    unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&t, NSRunLoopCommonModes) };
    t
}

// ---------------------------------------------------------------- asking Finder

struct Ask(Retained<NSAppleScript>);

impl Ask {
    fn new(question: &str) -> Ask {
        let s = format!("with timeout of 5 seconds\ntell application \"Finder\"\n{question}\nend tell\nend timeout");
        Ask(NSAppleScript::initWithSource(NSAppleScript::alloc(), &NSString::from_str(&s)).expect("a valid script"))
    }

    fn run(&self) -> Result<Retained<NSAppleEventDescriptor>, i32> {
        let mut e: *mut NSDictionary<NSString, AnyObject> = std::ptr::null_mut();
        let r: Option<Retained<NSAppleEventDescriptor>> = unsafe { msg_send![&*self.0, executeAndReturnError: &mut e] };
        r.ok_or_else(|| {
            let code = unsafe { e.as_ref() }.and_then(|e| e.objectForKey(ns_string!("NSAppleScriptErrorNumber")));
            code.and_then(|c| c.downcast::<NSNumber>().ok()).map_or(-1, |n| n.intValue())
        })
    }
}

fn items(d: &NSAppleEventDescriptor) -> impl Iterator<Item = Retained<NSAppleEventDescriptor>> + '_ {
    (1..=d.numberOfItems()).filter_map(|i| d.descriptorAtIndex(i))
}

fn point(d: &NSAppleEventDescriptor) -> Option<(i32, i32)> {
    (d.numberOfItems() == 2).then(|| Some((d.descriptorAtIndex(1)?.int32Value(), d.descriptorAtIndex(2)?.int32Value())))?
}

/// The same name can be stored in two ways on disk, so both sides are written out the same way.
fn plain(name: &NSString) -> String {
    name.decomposedStringWithCanonicalMapping().to_string()
}

fn finder_name(p: &Path) -> String {
    let n = p.file_name().unwrap_or_default().to_string_lossy().replace(':', "/");
    plain(&NSString::from_str(&n))
}

// ---------------------------------------------------------------- pictures

fn cg_image(mut px: Vec<u8>, w: usize, h: usize) -> CFRetained<CGImage> {
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        let m = |v: u8| ((v as u32 * a + 127) / 255) as u8;
        (p[0], p[1], p[2]) = (m(p[2]), m(p[1]), m(p[0]));
    }
    let data = CFData::from_bytes(&px);
    let from = CGDataProvider::with_cf_data(Some(&data)).expect("memory for a picture");
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).expect("sRGB");
    let info = CGBitmapInfo(CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0);
    unsafe {
        CGImage::new(w, h, 8, 32, w * 4, Some(&space), info, Some(&from), std::ptr::null(), false, CGColorRenderingIntent::RenderingIntentDefault)
    }
    .expect("memory for a picture")
}

/// A picture macOS can draw straight from, so a big one isn't kept in memory twice.
fn shared(w: usize, h: usize) -> CFRetained<IOSurfaceRef> {
    let n = |v: usize| CFNumber::new_i64(v as i64);
    let keys = unsafe { [kIOSurfaceWidth, kIOSurfaceHeight, kIOSurfaceBytesPerElement, kIOSurfacePixelFormat] };
    let values = [n(w), n(h), n(4), n(u32::from_be_bytes(*b"BGRA") as usize)];
    let about = CFDictionary::from_slices(&keys, &values.each_ref().map(|v| &**v));
    let s = unsafe { IOSurfaceRef::new(about.as_opaque()) }.expect("memory for the foil");
    unsafe { s.set_value(kIOSurfaceColorSpace, CFString::from_static_str("kCGColorSpaceSRGB").as_ref()) };
    s
}

/// Every frame of one foil, side by side in a single picture.
struct Sheet {
    image: CFRetained<IOSurfaceRef>,
    cells: Retained<NSArray<AnyObject>>,
    first: CGRect,
}

impl Sheet {
    fn new(foil: &Foil, fps: u32, cell: usize) -> Sheet {
        let n = (LOOP * fps as f32) as usize;
        let rows = n.div_ceil(COLS);
        let (w, h) = (COLS * cell, rows * cell);
        let image = shared(w, h);
        let painter = foil.painter();
        let line = image.bytes_per_row();
        unsafe { image.lock(IOSurfaceLockOptions(0), std::ptr::null_mut()) };
        // Ours alone until it is unlocked below.
        let px = unsafe { std::slice::from_raw_parts_mut(image.base_address().as_ptr().cast::<u8>(), line * h) };
        for i in 0..n {
            let (x0, y0) = (i % COLS * cell, i / COLS * cell);
            for (j, c) in painter.frame(cell, i as f32 / n as f32).iter().enumerate() {
                let at = (y0 + j / cell) * line + (x0 + j % cell) * 4;
                (0..3).for_each(|k| px[at + 2 - k] = (c[k] * 255.0 + 0.5) as u8);
                px[at + 3] = 255;
            }
        }
        unsafe { image.unlock(IOSurfaceLockOptions(0), std::ptr::null_mut()) };
        let rect = |i: usize| CGRect {
            origin: CGPoint { x: (i % COLS) as f64 / COLS as f64, y: 1.0 - (i / COLS + 1) as f64 / rows as f64 },
            size: CGSize { width: 1.0 / COLS as f64, height: 1.0 / rows as f64 },
        };
        let cells: Vec<Retained<AnyObject>> = (0..n).map(|i| unsafe { NSValue::valueWithRect(rect(i)) }.into()).collect();
        Sheet { image, cells: NSArray::from_retained_slice(&cells), first: rect(0) }
    }
}

// ---------------------------------------------------------------- one folder

struct Icon {
    id: String,
    name: String,
    where_is: Ask,
    fps: f32,
    sheet: Rc<Sheet>,
    window: Retained<NSWindow>,
    group: Retained<CALayer>,
    foil: Retained<CALayer>,
    at: Cell<(i32, i32)>,
    away: Cell<bool>,
    turn: Cell<u32>,
    gone: Cell<bool>,
}

impl Icon {
    fn new(e: &Entry, files: &Path, sheet: Rc<Sheet>, size: CGFloat, scale: CGFloat, mtm: MainThreadMarker) -> Option<Icon> {
        let cell = (size * scale) as u32;
        let layer = |name: &str| {
            let im = image::open(files.join(name).with_extension("png")).ok()?.into_rgba8();
            let im = imageops::resize(&im, cell, cell, FilterType::CatmullRom);
            let l = CALayer::new();
            l.setContentsScale(scale);
            l.setFrame(square(size));
            unsafe { l.setContents(Some(cg_image(im.into_raw(), cell as usize, cell as usize).as_ref())) };
            Some(l)
        };
        let (under, mask, over) = (layer("under")?, layer("mask")?, layer("over")?);
        let (foil, group) = (CALayer::new(), CALayer::new());
        foil.setContentsScale(scale);
        foil.setFrame(square(size));
        unsafe { foil.setContents(Some(sheet.image.as_ref())) };
        foil.setContentsRect(sheet.first);
        unsafe { foil.setMask(Some(&mask)) };
        group.setFrame(square(size));
        [&under, &foil, &over].into_iter().for_each(|l| group.addSublayer(l));

        let new: Allocated<NSWindow> = NSWindow::alloc(mtm);
        let w = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(new, square(size), NSWindowStyleMask::Borderless, NSBackingStoreType::Buffered, false)
        };
        w.setOpaque(false);
        w.setBackgroundColor(Some(&NSColor::clearColor()));
        w.setHasShadow(false);
        w.setIgnoresMouseEvents(true);
        unsafe { w.setReleasedWhenClosed(false) };
        w.setAnimationBehavior(NSWindowAnimationBehavior::None);
        w.setLevel(CGWindowLevelForKey(CGWindowLevelKey::DesktopIconWindowLevelKey) as isize + 1);
        w.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle,
        );
        let v = NSView::new(mtm);
        v.setWantsLayer(true);
        w.setContentView(Some(&v));
        v.layer()?.addSublayer(&group);

        let name = finder_name(&e.path);
        let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
        Some(Icon {
            id: e.id.clone(),
            where_is: Ask::new(&format!("get desktop position of item \"{quoted}\" of desktop")),
            name,
            fps: e.fps.unwrap_or(24) as f32,
            sheet,
            window: w,
            group,
            foil,
            at: Cell::new((i32::MIN, 0)),
            away: Cell::new(false),
            turn: Cell::new(0),
            gone: Cell::new(false),
        })
    }

    fn in_view(&self) -> bool {
        self.window.isVisible() && self.window.occlusionState().contains(NSWindowOcclusionState::Visible)
    }

    fn play(&self, on: bool) {
        let key = ns_string!("play");
        if !on {
            return self.foil.removeAnimationForKey(key);
        }
        if unsafe { self.foil.animationForKey(key) }.is_some() {
            return;
        }
        let a = CAKeyframeAnimation::animationWithKeyPath(Some(ns_string!("contentsRect")));
        unsafe {
            a.setValues(Some(&self.sheet.cells));
            a.setCalculationMode(kCAAnimationDiscrete);
        }
        a.setDuration(LOOP as f64);
        a.setRepeatCount(f32::INFINITY);
        a.setPreferredFrameRateRange(CAFrameRateRange { minimum: self.fps, maximum: self.fps, preferred: self.fps });
        self.foil.addAnimation_forKey(&a, Some(key));
    }

    fn fade(&self, to: f32, secs: f64) {
        CATransaction::begin();
        CATransaction::setAnimationDuration(secs);
        self.group.setOpacity(to);
        CATransaction::commit();
    }

    fn show(&self) {
        self.away.set(false);
        // From the first frame, because that is what the still icon underneath looks like.
        self.play(false);
        self.play(true);
        self.fade(1.0, 0.15);
    }

    fn hit(&self, m: NSPoint) -> bool {
        let f = self.window.frame();
        let (x, y) = (m.x - f.origin.x, m.y - f.origin.y);
        self.in_view() && x > -40.0 && x < f.size.width + 40.0 && y > -45.0 && y < f.size.height + 5.0
    }

    fn far(&self, m: NSPoint) -> f64 {
        let f = self.window.frame();
        (f.origin.x + f.size.width / 2.0 - m.x).hypot(f.origin.y + f.size.height / 2.0 - m.y)
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        self.play(false);
        self.window.orderOut(None);
        self.window.close();
    }
}

fn square(size: CGFloat) -> CGRect {
    CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: size, height: size } }
}

// ---------------------------------------------------------------- the player

#[derive(Default)]
struct Desk {
    at: HashMap<String, (i32, i32)>,
    size: f64,
    picked: HashSet<String>,
}

struct Player {
    mtm: MainThreadMarker,
    places: Ask,
    size: Ask,
    picked: Ask,
    desk: RefCell<Desk>,
    icons: RefCell<Vec<Rc<Icon>>>,
    sheets: RefCell<HashMap<String, Rc<Sheet>>>,
    held: RefCell<Vec<Rc<Icon>>>,
    down: Cell<NSPoint>,
    trouble: Cell<i32>,
    loud: bool,
}

type P = &'static Player;

fn pressed() -> bool {
    NSEvent::pressedMouseButtons() & 1 != 0
}

fn moved(a: NSPoint) -> bool {
    let m = NSEvent::mouseLocation();
    (m.x - a.x).hypot(m.y - a.y) > 3.0
}

fn finder_in_front() -> bool {
    let front = NSWorkspace::sharedWorkspace().frontmostApplication().and_then(|a| a.bundleIdentifier());
    front.is_some_and(|b| b.to_string() == "com.apple.finder")
}

impl Player {
    fn say(&self, s: impl FnOnce() -> String) {
        if self.loud {
            println!("{}", s());
        }
    }

    fn picked(&self) -> HashSet<String> {
        // Names come straight out of Finder's answer, so one question is enough however many are selected.
        const NAME: u32 = u32::from_be_bytes(*b"seld");
        let Ok(r) = self.picked.run() else { return HashSet::new() };
        let name = |d: Retained<NSAppleEventDescriptor>| {
            let n: Option<Retained<NSAppleEventDescriptor>> = unsafe { msg_send![&*d, descriptorForKeyword: NAME] };
            Some(plain(&*n?.stringValue()?))
        };
        items(&r).filter_map(name).collect()
    }

    /// Asks Finder where everything is. Never call this while the mouse button is down: it holds Finder up.
    fn look(&self, all: bool) -> bool {
        let r = match self.places.run() {
            Ok(r) if r.numberOfItems() == 2 => r,
            Ok(_) => return false,
            Err(code) => {
                self.report(code);
                return false;
            }
        };
        self.report(0);
        let (Some(names), Some(points)) = (r.descriptorAtIndex(1), r.descriptorAtIndex(2)) else { return false };
        let at = items(&names).zip(items(&points)).filter_map(|(n, p)| Some((plain(&*n.stringValue()?), point(&p)?))).collect();
        self.desk.borrow_mut().at = at;
        if all {
            let size = self.size.run().map_or(64.0, |d| d.int32Value() as f64);
            let picked = self.picked();
            let mut d = self.desk.borrow_mut();
            (d.size, d.picked) = (size, picked);
        }
        true
    }

    /// Leaves a note the app can read, so it can explain a missing permission.
    fn report(&self, code: i32) {
        if self.trouble.replace(code) != code {
            let _ = std::fs::write(store::dir().join("player.json"), format!("{{\"finder\":{code}}}"));
        }
    }

    /// Matches the windows to the saved list. Folders that haven't changed carry on undisturbed.
    fn reload(&'static self) {
        let Ok(s) = Store::open() else { return };
        let want: Vec<&Entry> = s.list.folders.iter().filter(|e| e.moves() && !e.off()).collect();
        if want.is_empty() {
            std::process::exit(0);
        }
        let size = self.desk.borrow().size;
        let scale = NSScreen::screens(self.mtm).firstObject().map_or(2.0, |s| s.backingScaleFactor());
        let old = self.icons.take();
        let mut sheets = HashMap::new();
        let mut icons = Vec::new();
        for e in want {
            if let Some(i) = old.iter().find(|i| i.id == e.id && i.window.frame().size.width == size) {
                sheets.extend(self.sheets.borrow().iter().find(|(_, s)| Rc::ptr_eq(s, &i.sheet)).map(|(k, s)| (k.clone(), s.clone())));
                icons.push(i.clone());
                continue;
            }
            let (fps, cell) = (e.fps.unwrap_or(24).clamp(1, 60), (size * scale) as usize);
            let key = format!("{fps} {cell} {}", serde_json::to_string(&e.look.foil).unwrap_or_default());
            let kept = self.sheets.borrow().get(&key).cloned();
            let sheet = sheets.entry(key).or_insert_with(|| kept.unwrap_or_else(|| Rc::new(Sheet::new(&e.look.foil, fps, cell)))).clone();
            let Some(icon) = Icon::new(e, &s.files(&e.id), sheet, size, scale, self.mtm).map(Rc::new) else { continue };
            let weak = Rc::downgrade(&icon);
            let seen = RcBlock::new(move |_: NonNull<NSNotification>| {
                if let Some(i) = weak.upgrade() {
                    i.play(!i.away.get() && i.in_view());
                }
            });
            unsafe {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(NSWindowDidChangeOcclusionStateNotification),
                    Some(icon.window.as_ref()),
                    None,
                    &seen,
                )
            };
            icons.push(icon);
        }
        *self.sheets.borrow_mut() = sheets;
        *self.icons.borrow_mut() = icons;
        self.place_all();
        self.say(|| format!("{} moving, {} sets of frames", self.icons.borrow().len(), self.sheets.borrow().len()));
    }

    fn place(&self, i: &Icon) {
        let d = self.desk.borrow();
        let Some(p) = d.at.get(&i.name).copied() else {
            // Finder can miss a folder for a moment while it is being renamed, so wait for a second miss.
            if i.gone.replace(true) {
                i.window.orderOut(None);
            }
            return;
        };
        i.gone.set(false);
        if i.at.replace(p) != p {
            let top = NSScreen::screens(self.mtm).firstObject().map_or(0.0, |s| s.frame().size.height);
            i.window.setFrameOrigin(NSPoint { x: p.0 as f64 - d.size / 2.0, y: top - p.1 as f64 - d.size / 2.0 });
        }
        if !i.window.isVisible() {
            i.window.orderFrontRegardless();
            i.play(true);
        }
    }

    fn place_all(&self) {
        self.icons.borrow().iter().filter(|i| !i.away.get()).for_each(|i| self.place(i));
    }

    fn refresh(&'static self) {
        if NSEvent::pressedMouseButtons() != 0 || !self.held.borrow().is_empty() {
            return later(1.0, || self.refresh());
        }
        Store::mend(|e| e.moves());
        let stopped = |s: Store| s.list.folders.iter().any(|e| e.off() && self.icons.borrow().iter().any(|i| i.id == e.id));
        if Store::open().is_ok_and(stopped) {
            return self.reload();
        }
        let size = self.desk.borrow().size;
        if self.look(true) {
            if self.desk.borrow().size != size {
                return self.reload();
            }
            self.place_all();
        }
    }

    // ---- dragging one icon or a selected group

    fn lift(&'static self, group: Vec<Rc<Icon>>) {
        self.say(|| format!("drag: {} hidden", group.len()));
        for i in &group {
            i.away.set(true);
            i.turn.set(i.turn.get() + 1);
            i.fade(0.0, 0.06);
            let (i, turn) = (i.clone(), i.turn.get());
            later(0.08, move || {
                if i.away.get() && i.turn.get() == turn {
                    i.play(false);
                    i.window.orderOut(None);
                }
            });
        }
        CATransaction::flush();
        *self.held.borrow_mut() = group;
        every(0.2, || {
            if !self.held.borrow().is_empty() && !pressed() {
                self.drop_held();
            }
            !self.held.borrow().is_empty()
        });
    }

    fn drop_held(&'static self) {
        let group = self.held.take().into_iter().map(|i| (i.turn.get(), i)).collect();
        self.settle(group, &[0.01, 0.02, 0.02, 0.03, 0.05, 0.1, 0.15, 0.2], Instant::now());
    }

    /// Waits for Finder to move one icon before showing any of them again.
    fn settle(&'static self, group: Vec<(u32, Rc<Icon>)>, waits: &'static [f64], since: Instant) {
        later(waits[0], move || {
            let group: Vec<_> = group.into_iter().filter(|(t, i)| i.turn.get() == *t).collect();
            let Some((_, lead)) = group.first() else { return };
            let p = lead.where_is.run().ok().and_then(|d| point(&d));
            if p == Some(lead.at.get()) && waits.len() > 1 {
                return self.settle(group, &waits[1..], since);
            }
            match p {
                Some(p) if group.len() == 1 => {
                    self.desk.borrow_mut().at.insert(lead.name.clone(), p);
                }
                _ => {
                    self.look(false);
                }
            }
            for (_, i) in &group {
                self.place(i);
                i.show();
            }
            CATransaction::flush();
            self.say(|| format!("drop: {} back after {} ms", group.len(), since.elapsed().as_millis()));
            later(0.8, || self.refresh());
        });
    }

    fn mouse_down(&'static self) {
        let at = NSEvent::mouseLocation();
        self.down.set(at);
        let icons = self.icons.borrow();
        let on = icons.iter().filter(|i| i.hit(at)).min_by(|a, b| a.far(at).total_cmp(&b.far(at))).cloned();
        let picked = &self.desk.borrow().picked;
        let group: Vec<Rc<Icon>> = icons.iter().filter(|i| picked.contains(&i.name)).cloned().collect();
        if on.is_none() && (group.is_empty() || !finder_in_front()) {
            return;
        }
        // Only the counter is read, never what is being dragged.
        let drags = NSPasteboard::pasteboardWithName(unsafe { NSPasteboardNameDrag });
        let before = drags.changeCount();
        let in_group = on.as_ref().is_some_and(|i| picked.contains(&i.name));
        every(1.0 / 60.0, move || {
            if !pressed() {
                return false;
            }
            if !moved(at) {
                return true;
            }
            match &on {
                Some(i) if !in_group => self.lift(vec![i.clone()]),
                Some(_) => self.lift(group.clone()),
                None if drags.changeCount() != before => self.lift(group.clone()),
                None => return true,
            }
            false
        });
    }

    fn mouse_up(&'static self) {
        if !self.held.borrow().is_empty() {
            return self.drop_held();
        }
        if !finder_in_front() {
            return;
        }
        if moved(self.down.get()) {
            later(0.03, || self.refresh());
        } else {
            later(0.05, || {
                if !pressed() {
                    let p = self.picked();
                    self.desk.borrow_mut().picked = p;
                }
            });
        }
        later(0.7, || self.refresh());
    }
}

fn lock_file() -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(store::dir())?;
    std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(store::dir().join("player.lock"))
}

/// True if stickers can move on this desktop.
pub fn can_move() -> bool {
    true
}

pub fn running() -> bool {
    lock_file().is_ok_and(|f| unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0)
}

/// Tells one build of the app from another, so an update never leaves an old player running.
fn build() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let made = std::fs::metadata(&exe).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    format!("{} {}", made.unwrap_or_default().as_millis(), exe.display())
}

/// Stops a player that belongs to another build, and waits for it to go.
pub fn retire_old() {
    if !running() {
        return;
    }
    let note = std::fs::read_to_string(store::dir().join("player.lock")).unwrap_or_default();
    let Some((pid, made)) = note.split_once(' ') else { return };
    // The lock is held, so this number still belongs to the player that wrote it.
    let Some(pid) = pid.parse::<i32>().ok().filter(|p| *p > 1 && made != build()) else { return };
    unsafe { libc::kill(pid, libc::SIGTERM) };
    for _ in 0..40 {
        if !running() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Tells a running player to read the list again.
pub fn nudge() {
    let c = NSDistributedNotificationCenter::defaultCenter();
    unsafe { c.postNotificationName_object_userInfo_deliverImmediately(&NSString::from_str(CHANGED), None, None, true) };
}

// ---------------------------------------------------------------- opening the app while the player runs

define_class!(
    /// To macOS the player and the window are the same app, and it asks whichever started first to open
    /// again or to open a picture. After a restart that is always the player, so it passes that on.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Door;

    unsafe impl NSObjectProtocol for Door {}

    unsafe impl NSApplicationDelegate for Door {
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn open_again(&self, _app: &NSApplication, _visible: bool) -> bool {
            to_window(Vec::new());
            false
        }

        #[unsafe(method(application:openURLs:))]
        fn open_these(&self, _app: &NSApplication, urls: &NSArray<NSURL>) {
            to_window(urls.iter().filter_map(|u| u.path()).map(|p| p.to_string().into()).collect());
        }
    }
);

/// Being asked to open makes macOS treat the player as an ordinary app, with an icon in the Dock. This undoes that.
fn stay_hidden() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    if app.activationPolicy() != NSApplicationActivationPolicy::Prohibited {
        // Going there directly isn't always allowed.
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    }
}

/// Brings the window to the front, or opens one. It gets these pictures, if there are any.
pub fn to_window(paths: Vec<PathBuf>) {
    stay_hidden();
    let Some(name) = NSBundle::mainBundle().bundleIdentifier() else { return };
    let me = std::process::id() as i32;
    let copies = NSRunningApplication::runningApplicationsWithBundleIdentifier(&name);
    if let Some(window) = copies.iter().find(|a| a.processIdentifier() != me && !a.isTerminated()) {
        let list = NSString::from_str(&serde_json::to_string(&paths).unwrap_or_default());
        let c = NSDistributedNotificationCenter::defaultCenter();
        unsafe { c.postNotificationName_object_userInfo_deliverImmediately(&NSString::from_str(OPEN), Some(&list), None, true) };
        window.unhide();
        window.activateWithOptions(NSApplicationActivationOptions::ActivateAllWindows);
    } else if let Some(app) = super::bundle() {
        // Waiting for it means that a second click finds the window this one opened.
        let _ = Command::new("/usr/bin/open").arg("-n").arg("-a").arg(app).args(paths).status();
    }
    stay_hidden();
}

/// Calls `f` in the window whenever the player passes something on. The list is often empty.
pub fn on_passed_on(f: impl Fn(Vec<PathBuf>) + 'static) {
    let heard = RcBlock::new(move |n: NonNull<NSNotification>| {
        let list = unsafe { n.as_ref() }.object().and_then(|o| o.downcast::<NSString>().ok());
        f(list.and_then(|l| serde_json::from_str(&l.to_string()).ok()).unwrap_or_default())
    });
    let c = NSDistributedNotificationCenter::defaultCenter();
    let keep = unsafe { c.addObserverForName_object_queue_usingBlock(Some(&NSString::from_str(OPEN)), None, None, &heard) };
    // It has to last as long as the app does.
    std::mem::forget(keep);
}

pub fn run() {
    // Only one player at a time. The lock goes away by itself when this program ends.
    let Ok(mut lock) = lock_file() else { return };
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return;
    }
    let _ = lock.set_len(0).and_then(|_| write!(lock, "{} {}", std::process::id(), build()));
    let mtm = MainThreadMarker::new().expect("the main thread");
    // Said before the app starts. Said later, the Dock has already seen a second Slapfold and keeps it as a recent app.
    if let Some(info) = NSBundle::mainBundle().infoDictionary() {
        let _: () = unsafe { msg_send![&*info, setObject: ns_string!("1"), forKey: ns_string!("LSBackgroundOnly")] };
    }
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    let door: Retained<Door> = unsafe { msg_send![Door::alloc(mtm), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*door)));
    super::on_right_click(to_window);
    let p: P = Box::leak(Box::new(Player {
        mtm,
        places: Ask::new("return {name of every folder of desktop, desktop position of every folder of desktop}"),
        size: Ask::new("get icon size of icon view options of window of desktop"),
        picked: Ask::new("get selection"),
        desk: RefCell::default(),
        icons: RefCell::default(),
        sheets: RefCell::default(),
        held: RefCell::default(),
        down: Cell::new(NSPoint { x: 0.0, y: 0.0 }),
        trouble: Cell::new(1),
        loud: std::env::var_os("SLAPFOLD_LOUD").is_some(),
    }));

    // Finder may not be ready just after login, and the permission may not have been given yet.
    later(0.05, move || start(p));
    fn start(p: P) {
        if p.look(true) {
            return p.reload();
        }
        // Nothing left to move, so there is no reason to keep asking.
        if Store::open().is_ok_and(|s| !s.list.folders.iter().any(|e| e.moves() && !e.off())) {
            std::process::exit(0);
        }
        later(3.0, move || start(p))
    }

    let changed = RcBlock::new(move |_: NonNull<NSNotification>| {
        if p.desk.borrow().size > 0.0 && p.look(true) {
            p.reload()
        }
    });
    let again = RcBlock::new(move |_: NonNull<NSNotification>| later(1.0, move || p.refresh()));
    let down = RcBlock::new(move |_: NonNull<NSEvent>| p.mouse_down());
    let up = RcBlock::new(move |_: NonNull<NSEvent>| p.mouse_up());
    let _keep = unsafe {
        (
            NSDistributedNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(&NSString::from_str(CHANGED)),
                None,
                None,
                &changed,
            ),
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
                None,
                &again,
            ),
            NSWorkspace::sharedWorkspace().notificationCenter().addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidWakeNotification),
                None,
                None,
                &again,
            ),
            NSEvent::addGlobalMonitorForEventsMatchingMask_handler(NSEventMask::LeftMouseDown, &down),
            NSEvent::addGlobalMonitorForEventsMatchingMask_handler(NSEventMask::LeftMouseUp, &up),
            NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                ns_string!("Following the folder icons"),
            ),
        )
    };
    every(15.0, move || {
        p.refresh();
        true
    })
    .setTolerance(3.0);
    app.run();
    drop(lock);
}
