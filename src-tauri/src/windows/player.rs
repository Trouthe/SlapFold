//! Plays moving foil over folders on the Windows desktop.
//!
//! Explorer can't animate icons, so each moving folder gets a small see-through window that ignores
//! the mouse and sits between the desktop and everything else. Frames are drawn once and shared by
//! all folders with the same foil. While a window covers a sticker, nothing is drawn for it.

use super::{bgra, wide};
use crate::foil::{Foil, LOOP};
use crate::store::{self, Entry, Store};
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("SlapfoldPlayer");
const STICKER: PCWSTR = w!("SlapfoldSticker");
/// Sent by the app whenever the list of folders changes.
const CHANGED: u32 = WM_APP + 1;

/// How long to keep asking where a dropped folder went, in milliseconds after the drop.
const ASK: [u64; 7] = [20, 50, 90, 150, 250, 400, 600];
const FADE_OUT: f32 = 0.06;
const FADE_IN: f32 = 0.15;

// Messages can arrive in the middle of a question to Explorer, so they only leave a note here.
static RELOAD: AtomicBool = AtomicBool::new(false);
static REFRESH: AtomicBool = AtomicBool::new(false);
static RESTART: AtomicBool = AtomicBool::new(false);
static QUIT: AtomicBool = AtomicBool::new(false);
static TASKBAR: AtomicU32 = AtomicU32::new(0);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

// ---------------------------------------------------------------- asking Explorer

/// Explorer's own name for one item on the desktop.
struct Item(*mut ITEMIDLIST);

impl Drop for Item {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0 as *const _)) };
    }
}

struct Desk {
    view: IFolderView2,
    /// The window that draws the icons, and the top window it belongs to.
    list: HWND,
    top: HWND,
}

impl Desk {
    fn find() -> windows::core::Result<Desk> {
        unsafe {
            let all: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
            let mut h = 0;
            let (place, none) = (VARIANT::from(CSIDL_DESKTOP as i32), VARIANT::default());
            let desktop = all.FindWindowSW(&place, &none, SWC_DESKTOP, &mut h, SWFO_NEEDDISPATCH)?;
            let browser: IShellBrowser = desktop.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
            let shell = browser.QueryActiveShellView()?;
            let list = FindWindowExW(Some(shell.GetWindow()?), None, w!("SysListView32"), None)?;
            Ok(Desk { view: shell.cast()?, list, top: GetAncestor(list, GA_ROOT) })
        }
    }

    fn alive(&self) -> bool {
        unsafe { IsWindow(Some(self.list)).as_bool() }
    }

    /// The size of icons as Explorer gives it, before any scaling of the screen.
    fn size(&self) -> Option<i32> {
        let (mut mode, mut size) = (FOLDERVIEWMODE::default(), 0);
        unsafe { self.view.GetViewModeAndIconSize(&mut mode, &mut size) }.ok()?;
        (size > 0).then_some(size)
    }

    /// Goes through the desktop once and picks out the folders in `want`.
    fn items(&self, want: &[PathBuf]) -> HashMap<String, Item> {
        let want: Vec<String> = want.iter().map(|p| key(p)).collect();
        let mut found = HashMap::new();
        unsafe {
            for i in 0..self.view.ItemCount(SVGIO_ALLVIEW).unwrap_or(0) {
                let Ok(item) = self.view.GetItem::<IShellItem>(i) else { continue };
                let Ok(name) = item.GetDisplayName(SIGDN_FILESYSPATH) else { continue };
                let path = name.to_string().unwrap_or_default().to_lowercase();
                CoTaskMemFree(Some(name.0.cast()));
                if want.contains(&path) {
                    if let Ok(p) = self.view.Item(i) {
                        found.insert(path, Item(p));
                    }
                }
            }
        }
        found
    }

    /// Where an item is, in screen pixels.
    fn place(&self, item: &Item) -> Option<(i32, i32)> {
        unsafe {
            let mut p = self.view.GetItemPosition(item.0).ok()?;
            ClientToScreen(self.list, &mut p).as_bool().then_some((p.x, p.y))
        }
    }

    fn picked(&self, item: &Item) -> bool {
        unsafe { self.view.GetSelectionState(item.0) }.is_ok_and(|s| s & SVSI_SELECT.0 as u32 != 0)
    }

    /// True if nothing covers the desktop at this point. Our own windows don't count, because the mouse passes through them.
    fn bare(&self, x: i32, y: i32) -> bool {
        unsafe {
            let w = WindowFromPoint(POINT { x, y });
            !w.is_invalid() && GetAncestor(w, GA_ROOT) == self.top
        }
    }
}

fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

// ---------------------------------------------------------------- pictures

/// A square picture that Windows can draw from and we can write to.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    px: *mut u8,
    n: usize,
}

impl Canvas {
    fn new(n: usize) -> Option<Canvas> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: n as i32,
                    // Negative means the first line is at the top.
                    biHeight: -(n as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut px = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut px, None, 0) else {
                let _ = DeleteDC(dc);
                return None;
            };
            let old = SelectObject(dc, bitmap.into());
            Some(Canvas { dc, bitmap, old, px: px.cast(), n })
        }
    }

    fn pixels(&mut self) -> &mut [u8] {
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.px, self.n * self.n * 4)
        }
    }

    /// Copies what is on the screen right now.
    fn grab(&mut self, x: i32, y: i32) -> bool {
        unsafe {
            let screen = GetDC(None);
            let ok = BitBlt(self.dc, 0, 0, self.n as i32, self.n as i32, Some(screen), x, y, SRCCOPY).is_ok();
            ReleaseDC(None, screen);
            ok
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Every frame of one foil, one after another.
struct Sheet {
    px: Vec<u8>,
    frames: usize,
}

impl Sheet {
    fn new(foil: &Foil, fps: u32, n: usize) -> Sheet {
        let frames = (LOOP * fps as f32) as usize;
        let painter = foil.painter();
        let mut px = Vec::with_capacity(frames * n * n * 4);
        for i in 0..frames {
            let frame = painter.frame(n, i as f32 / frames as f32);
            px.extend(frame.iter().flat_map(|c| [c[2], c[1], c[0], 1.0].map(|v| (v * 255.0 + 0.5) as u8)));
        }
        Sheet { px, frames }
    }
}

/// A sticker with the foil taken out: what each pixel shows anyway, and how much foil it lets through.
struct Weave {
    base: Vec<u8>,
    foil: Vec<u16>,
}

impl Weave {
    /// All three layers have their colours multiplied by their opacity.
    fn new(under: &[u8], mask: &[u8], over: &[u8]) -> Weave {
        let n = under.len() / 4;
        let (mut base, mut foil) = (vec![0; n * 4], vec![0; n * 4]);
        for i in 0..n {
            let a = |l: &[u8]| l[i * 4 + 3] as f32 / 255.0;
            let clear = 1.0 - a(over);
            for c in i * 4..i * 4 + 4 {
                base[c] = (under[c] as f32 * (1.0 - a(mask)) * clear + over[c] as f32) as u8;
                foil[c] = (a(mask) * clear * 256.0 + 0.5) as u16;
            }
        }
        Weave { base, foil }
    }

    fn draw(&self, frame: &[u8], out: &mut [u8]) {
        for (((o, b), k), f) in out.iter_mut().zip(&self.base).zip(&self.foil).zip(frame) {
            *o = b.saturating_add(((*f as u32 * *k as u32 + 128) >> 8) as u8);
        }
    }
}

/// How different a piece of the screen is from a still icon, from 0 to 255. Only solid pixels count,
/// because the wallpaper shows through the rest.
fn gap(screen: &[u8], width: usize, at: (usize, usize), solid: &[(usize, usize, [u8; 3])]) -> f32 {
    let sum: u32 = solid
        .iter()
        .map(|(x, y, c)| {
            let i = ((at.1 + y) * width + at.0 + x) * 4;
            (0..3).map(|k| screen[i + k].abs_diff(c[k]) as u32).sum::<u32>()
        })
        .sum();
    sum as f32 / (solid.len().max(1) * 3) as f32
}

/// Up to about 400 solid pixels spread over a still icon.
fn solid(still: &[u8], n: usize) -> Vec<(usize, usize, [u8; 3])> {
    let all: Vec<_> = (0..n * n)
        .filter(|i| still[i * 4 + 3] == 255)
        .map(|i| (i % n, i / n, [still[i * 4], still[i * 4 + 1], still[i * 4 + 2]]))
        .collect();
    let step = (all.len() / 400).max(1);
    all.into_iter().step_by(step).collect()
}

/// Close enough to be the same picture.
const SAME: f32 = 14.0;

// ---------------------------------------------------------------- one folder

struct Icon {
    id: String,
    path: PathBuf,
    item: Option<Item>,
    fps: u32,
    sheet: Rc<Sheet>,
    weave: Weave,
    solid: Vec<(usize, usize, [u8; 3])>,
    canvas: Canvas,
    window: HWND,
    n: usize,
    /// Where Explorer says the item is, and how far from there it really draws the picture.
    at: Option<(i32, i32)>,
    shift: Option<(i32, i32)>,
    tries: u32,
    since: Instant,
    frame: usize,
    seen: bool,
    shown: bool,
    /// Hidden while it is being dragged.
    away: bool,
    alpha: f32,
}

impl Icon {
    fn new(e: &Entry, files: &Path, sheet: Rc<Sheet>, n: usize, desk: &Desk) -> Option<Icon> {
        let open = |name: &str| Some(bgra(&image::open(files.join(name).with_extension("png")).ok()?.into_rgba8(), n));
        let weave = Weave::new(&open("under")?, &open("mask")?, &open("over")?);
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                STICKER,
                w!(""),
                WS_POPUP,
                0,
                0,
                n as i32,
                n as i32,
                // Belonging to the desktop keeps it there when everything else is swept aside.
                Some(desk.top),
                None,
                None,
                None,
            )
        };
        Some(Icon {
            id: e.id.clone(),
            path: e.path.clone(),
            item: None,
            fps: e.fps.unwrap_or(24).clamp(1, 60),
            sheet,
            weave,
            solid: solid(&open("icon")?, n),
            canvas: Canvas::new(n)?,
            window: window.ok()?,
            n,
            at: None,
            shift: None,
            tries: 0,
            since: Instant::now(),
            frame: usize::MAX,
            seen: false,
            shown: false,
            away: false,
            alpha: 0.0,
        })
    }

    fn corner(&self) -> Option<(i32, i32)> {
        let (a, s) = (self.at?, self.shift?);
        Some((a.0 + s.0, a.1 + s.1))
    }

    /// Looks at a few spots on the sticker. One that isn't covered is enough to keep it moving.
    fn in_view(&self, desk: &Desk) -> bool {
        let Some((x, y)) = self.corner().or(self.at) else { return false };
        let n = self.n as i32;
        [(2, 2), (1, 1), (3, 1), (1, 3), (3, 3)].iter().any(|(i, j)| desk.bare(x + n * i / 4, y + n * j / 4))
    }

    /// Finds the still icon on the screen, which tells exactly where the moving one belongs.
    fn line_up(&mut self, desk: &Desk) -> bool {
        let Some((x, y)) = self.at else { return false };
        let reach = (self.n / 2).max(24);
        let side = self.n + reach * 2;
        let Some(mut c) = Canvas::new(side) else { return false };
        if !self.in_view(desk) || !c.grab(x - reach as i32, y - reach as i32) {
            return false;
        }
        let px = c.pixels();
        let all = (0..=reach * 2).flat_map(|j| (0..=reach * 2).map(move |i| (i, j)));
        let Some((g, at)) = all.map(|at| (gap(px, side, at, &self.solid), at)).min_by(|a, b| a.0.total_cmp(&b.0)) else { return false };
        if g < SAME && !self.solid.is_empty() {
            self.shift = Some((at.0 as i32 - reach as i32, at.1 as i32 - reach as i32));
        }
        g < SAME
    }

    /// True once Explorer has drawn the still icon where the moving one is going to be.
    fn is_drawn(&self) -> bool {
        let (Some((x, y)), Some(mut c)) = (self.corner(), Canvas::new(self.n)) else { return true };
        !c.grab(x, y) || gap(c.pixels(), self.n, (0, 0), &self.solid) < SAME
    }

    fn show(&mut self) {
        self.away = false;
        self.alpha = 0.0;
        // From the first frame, because that is what the still icon underneath looks like.
        self.since = Instant::now();
        self.frame = usize::MAX;
    }

    fn hide(&mut self) {
        if std::mem::take(&mut self.shown) {
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
        }
    }

    fn hit(&self, p: POINT) -> bool {
        let n = self.n as i32;
        self.seen && self.corner().is_some_and(|(x, y)| p.x > x - n / 3 && p.x < x + n + n / 3 && p.y > y - 4 && p.y < y + n + n * 3 / 4)
    }

    fn far(&self, p: POINT) -> i32 {
        let h = self.n as i32 / 2;
        self.corner().map_or(i32::MAX, |(x, y)| (x + h - p.x).abs().max((y + h - p.y).abs()))
    }

    /// Draws the frame for this moment, if it isn't on screen already. Returns when it is needed next.
    fn step(&mut self, now: Instant, passed: f32) -> Option<Duration> {
        let (Some((x, y)), false) = (self.corner(), self.away && self.alpha <= 0.0) else {
            self.hide();
            return None;
        };
        if !self.seen {
            return None;
        }
        let goal = if self.away { 0.0 } else { 1.0 };
        let fading = self.alpha != goal;
        let before = self.alpha;
        if self.away {
            self.alpha = (self.alpha - passed / FADE_OUT).max(0.0);
        } else {
            self.alpha = (self.alpha + passed.min(0.05) / FADE_IN).min(1.0);
        }
        let run = (now - self.since).as_secs_f64() * self.fps as f64;
        let frame = run as usize % self.sheet.frames;
        if frame != self.frame || self.alpha != before {
            if frame != self.frame {
                self.frame = frame;
                let size = self.n * self.n * 4;
                self.weave.draw(&self.sheet.px[frame * size..][..size], self.canvas.pixels());
            }
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (self.alpha * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
            let (to, size, from) = (POINT { x, y }, SIZE { cx: self.n as i32, cy: self.n as i32 }, POINT::default());
            let _ = unsafe {
                UpdateLayeredWindow(self.window, None, Some(&to), Some(&size), Some(self.canvas.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA)
            };
        }
        if !self.shown {
            self.shown = true;
            let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let _ = unsafe { SetWindowPos(self.window, Some(HWND_BOTTOM), 0, 0, 0, 0, keep) };
        }
        let next = Duration::from_secs_f64((1.0 - run.fract()) / self.fps as f64);
        Some(if fading { next.min(ms(10)) } else { next })
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

// ---------------------------------------------------------------- the player

/// What the left mouse button is doing. Numbers point into the list of icons.
enum Hand {
    Up,
    /// Pressed on the desktop or not, and where a drag of ours could start from.
    Down(bool, Option<(POINT, Option<usize>)>),
    Dragging(Vec<usize>),
    /// Let go. Explorer needs a moment to say where things went...
    Dropped(Vec<usize>, Instant, usize),
    /// ...and another to draw them there.
    Landed(Vec<usize>, Instant),
}

struct Player {
    desk: Option<Desk>,
    icons: Vec<Icon>,
    sheets: HashMap<String, Rc<Sheet>>,
    /// The icon size Explorer gave, and how many pixels that turned out to be.
    size: (i32, usize),
    hand: Hand,
    last: Instant,
    /// When to next check what is covered, ask Explorer for all places, and read the list.
    look: Instant,
    refresh: Instant,
    reload: Option<Instant>,
    loud: bool,
}

fn pressed() -> bool {
    unsafe {
        let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        GetAsyncKeyState(key.0 as i32) < 0
    }
}

fn mouse() -> POINT {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

impl Player {
    fn say(&self, s: impl FnOnce() -> String) {
        if self.loud {
            println!("{}", s());
        }
    }

    /// Works out how many pixels wide an icon is. Explorer's answer may or may not include the scaling
    /// of the screen, so both are held against what is really there.
    fn measure(&self, desk: &Desk, size: i32, s: &Store, want: &[&Entry], items: &HashMap<String, Item>) -> usize {
        let dpi = unsafe { GetDpiForWindow(desk.list) }.max(96) as i32;
        let scaled = (size * dpi + 48) / 96;
        if scaled == size {
            return size as usize;
        }
        let mut best = (SAME, scaled as usize);
        for e in want {
            let Some(at) = items.get(&key(&e.path)).and_then(|i| desk.place(i)) else { continue };
            let Ok(im) = image::open(s.files(&e.id).join("icon.png")) else { continue };
            let im = im.into_rgba8();
            for n in [size as usize, scaled as usize] {
                let (reach, solid) = ((n / 2).max(24), solid(&bgra(&im, n), n));
                let side = n + reach * 2;
                let Some(mut c) = Canvas::new(side) else { continue };
                if solid.is_empty() || !desk.bare(at.0 + size / 2, at.1 + size / 2) || !c.grab(at.0 - reach as i32, at.1 - reach as i32) {
                    continue;
                }
                let px = c.pixels();
                let all = (0..=reach * 2).flat_map(|j| (0..=reach * 2).map(move |i| (i, j)));
                let g = all.map(|at| gap(px, side, at, &solid)).fold(f32::MAX, f32::min);
                if g < best.0 {
                    best = (g, n);
                }
            }
            if best.0 < SAME {
                break;
            }
        }
        best.1
    }

    /// Matches the windows to the saved list. Folders that haven't changed carry on undisturbed.
    fn read_list(&mut self) {
        self.reload = None;
        let Ok(s) = Store::open() else { return };
        let want: Vec<&Entry> = s.list.folders.iter().filter(|e| e.moves() && !e.off()).collect();
        if want.is_empty() {
            return QUIT.store(true, Relaxed);
        }
        if self.desk.as_ref().is_none_or(|d| !d.alive()) {
            self.icons.clear();
            self.size = (0, 0);
            self.desk = Desk::find().map_err(|e| self.say(|| format!("no desktop yet: {e}"))).ok();
        }
        let Some((desk, size)) = self.desk.take().and_then(|d| d.size().map(|s| (d, s))) else {
            // Explorer may still be starting.
            self.reload = Some(Instant::now() + ms(2000));
            return;
        };
        let paths: Vec<PathBuf> = want.iter().map(|e| e.path.clone()).collect();
        let mut items = desk.items(&paths);
        if self.size.0 != size {
            self.icons.clear();
            self.size = (size, self.measure(&desk, size, &s, &want, &items));
        }
        let n = self.size.1;
        let mut old = std::mem::take(&mut self.icons);
        let mut sheets = HashMap::new();
        for e in want {
            let fps = e.fps.unwrap_or(24).clamp(1, 60);
            let name = format!("{fps} {}", serde_json::to_string(&e.look.foil).unwrap_or_default());
            let kept = self.sheets.get(&name).filter(|s| s.px.len() == s.frames * n * n * 4).cloned();
            let sheet = sheets.entry(name).or_insert_with(|| kept.unwrap_or_else(|| Rc::new(Sheet::new(&e.look.foil, fps, n)))).clone();
            let icon = match old.iter().position(|i| i.id == e.id) {
                Some(i) => Some(old.swap_remove(i)),
                None => Icon::new(e, &s.files(&e.id), sheet, n, &desk),
            };
            if let Some(mut icon) = icon {
                icon.item = items.remove(&key(&e.path));
                icon.at = icon.item.as_ref().and_then(|i| desk.place(i));
                self.icons.push(icon);
            }
        }
        self.sheets = sheets;
        self.desk = Some(desk);
        let now = Instant::now();
        (self.look, self.refresh) = (now, now + ms(15000));
        self.say(|| format!("{} moving, {} sets of frames, {} px", self.icons.len(), self.sheets.len(), n));
    }

    /// Asks Explorer where everything is.
    fn ask_places(&mut self) {
        self.refresh = Instant::now() + ms(15000);
        Store::mend(|e| e.moves());
        let stopped = |s: Store| s.list.folders.iter().any(|e| e.off() && self.icons.iter().any(|i| i.id == e.id));
        if Store::open().is_ok_and(stopped) {
            return self.read_list();
        }
        let Some(desk) = &self.desk else { return };
        if !desk.alive() || desk.size() != Some(self.size.0) {
            return self.read_list();
        }
        let place = |i: &Icon| i.item.as_ref().and_then(|p| desk.place(p));
        if self.icons.iter().any(|i| place(i).is_none()) {
            let paths: Vec<PathBuf> = self.icons.iter().map(|i| i.path.clone()).collect();
            let mut items = desk.items(&paths);
            self.icons.iter_mut().for_each(|i| i.item = items.remove(&key(&i.path)));
        }
        for i in &mut self.icons {
            let at = i.item.as_ref().and_then(|p| desk.place(p));
            if at != i.at {
                i.at = at;
                i.frame = usize::MAX;
            }
        }
    }

    /// Checks what is covered, and finds the exact spot for stickers that are new.
    fn look_around(&mut self, now: Instant) {
        self.look = now + ms(500);
        let Some(desk) = &self.desk else { return };
        let on = unsafe { IsWindowVisible(desk.list) }.as_bool();
        let known = self.icons.iter().find_map(|i| i.shift);
        let mut said = Vec::new();
        for i in &mut self.icons {
            let seen = on && i.in_view(desk);
            if !seen && !on {
                i.hide();
            }
            if seen != i.seen {
                said.push(format!("{}: {}", i.path.display(), if seen { "in view" } else { "covered" }));
            }
            i.seen = seen;
            if seen && i.shift.is_none() {
                i.tries += 1;
                if i.line_up(desk) {
                    i.show();
                } else if i.tries > 12 {
                    // It never looked right, perhaps because of a shortcut arrow or a colour filter.
                    let dpi = unsafe { GetDpiForWindow(desk.list) }.max(96) as i32;
                    i.shift = known.or(Some((0, 5 * dpi / 96)));
                    i.show();
                }
                if let Some(s) = i.shift {
                    said.push(format!("{}: lined up, {s:?} after {} tries", i.path.display(), i.tries));
                }
            }
        }
        said.into_iter().for_each(|s| self.say(|| s));
    }

    /// Follows the left button, so stickers get out of the way while folders are dragged.
    fn follow_hand(&mut self, now: Instant) {
        let Some(desk) = &self.desk else { return };
        let (down, p) = (pressed(), mouse());
        self.hand = match std::mem::replace(&mut self.hand, Hand::Up) {
            Hand::Up if down => {
                let on = self.icons.iter().enumerate().filter(|(_, i)| i.hit(p)).min_by_key(|(_, i)| i.far(p)).map(|(k, _)| k);
                let ours = desk.bare(p.x, p.y);
                Hand::Down(ours, ours.then_some((p, on)))
            }
            Hand::Up => Hand::Up,
            Hand::Down(ours, _) if !down => {
                if ours {
                    // A click can rename, sort or delete something, and moving one icon can push others along.
                    self.refresh = self.refresh.min(now + ms(700));
                }
                Hand::Up
            }
            Hand::Down(ours, Some((from, on))) if (p.x - from.x).abs().max((p.y - from.y).abs()) > 3 => {
                let picked = |i: &Icon| i.item.as_ref().is_some_and(|p| desk.picked(p));
                let who: Vec<usize> = (0..self.icons.len()).filter(|k| Some(*k) == on || picked(&self.icons[*k])).collect();
                if who.is_empty() {
                    Hand::Down(ours, None)
                } else {
                    who.iter().for_each(|k| self.icons[*k].away = true);
                    self.say(|| format!("drag: {} hidden", who.len()));
                    Hand::Dragging(who)
                }
            }
            Hand::Dragging(who) if !down => Hand::Dropped(who, now, 0),
            Hand::Dropped(who, since, step) if down || now >= since + ms(ASK[step]) => {
                let place = |i: &Icon| i.item.as_ref().and_then(|p| desk.place(p));
                let lead = &self.icons[who[0]];
                if !down && place(lead) == lead.at && step + 1 < ASK.len() {
                    Hand::Dropped(who, since, step + 1)
                } else {
                    for &k in &who {
                        self.icons[k].at = place(&self.icons[k]);
                    }
                    Hand::Landed(who, since)
                }
            }
            Hand::Landed(who, since) if down || now >= since + ms(700) || who.iter().all(|k| self.icons[*k].is_drawn()) => {
                who.iter().for_each(|k| self.icons[*k].show());
                self.say(|| format!("drop: {} back after {} ms", who.len(), (now - since).as_millis()));
                (self.look, self.refresh) = (now, now + ms(800));
                Hand::Up
            }
            same => same,
        };
    }

    /// Does everything that is due. Returns how long to sleep.
    fn turn(&mut self) -> Duration {
        let now = Instant::now();
        let passed = (now - self.last).as_secs_f32();
        self.last = now;
        if RESTART.swap(false, Relaxed) {
            // Explorer started again, or the screens changed: everything has to be found anew.
            self.icons.clear();
            self.desk = None;
            self.hand = Hand::Up;
            self.reload = Some(now + ms(1500));
        }
        if REFRESH.swap(false, Relaxed) {
            self.refresh = self.refresh.min(now + ms(1000));
        }
        if RELOAD.swap(false, Relaxed) {
            self.reload = Some(now);
        }
        let seen = self.icons.iter().any(|i| i.seen);
        if seen || !matches!(self.hand, Hand::Up) {
            self.follow_hand(now);
        }
        // Explorer shouldn't be disturbed in the middle of a drag.
        if matches!(self.hand, Hand::Up) {
            if self.reload.is_some_and(|t| now >= t) {
                self.read_list();
            } else if now >= self.refresh && self.desk.is_some() {
                self.ask_places();
            }
            if now >= self.look {
                self.look_around(now);
            }
        }
        let p = mouse();
        let mut sleep = [self.look, self.refresh].into_iter().chain(self.reload).map(|t| t.saturating_duration_since(now)).min().unwrap_or(ms(500));
        if !matches!(self.hand, Hand::Up) {
            sleep = ms(16);
        }
        for i in &mut self.icons {
            if let Some(next) = i.step(now, passed) {
                sleep = sleep.min(next);
                if i.far(p) < i.n as i32 * 2 {
                    sleep = sleep.min(ms(16));
                }
            }
        }
        sleep.clamp(ms(1), ms(2000))
    }
}

// ---------------------------------------------------------------- starting and stopping

unsafe extern "system" fn heard(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    match m {
        CHANGED => RELOAD.store(true, Relaxed),
        WM_CLOSE => QUIT.store(true, Relaxed),
        WM_ENDSESSION if a.0 != 0 => QUIT.store(true, Relaxed),
        WM_DISPLAYCHANGE => RESTART.store(true, Relaxed),
        WM_SETTINGCHANGE | WM_POWERBROADCAST => REFRESH.store(true, Relaxed),
        _ if m != 0 && m == TASKBAR.load(Relaxed) => RESTART.store(true, Relaxed),
        _ => return unsafe { DefWindowProcW(w, m, a, b) },
    }
    LRESULT(1)
}

unsafe extern "system" fn quiet(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(w, m, a, b) }
}

/// Held for as long as a player runs. Windows lets go of it by itself when the program ends.
fn lock() -> std::io::Result<File> {
    std::fs::create_dir_all(store::dir())?;
    let others_may_read = 1;
    std::fs::OpenOptions::new().create(true).truncate(false).write(true).share_mode(others_may_read).open(store::dir().join("player.lock"))
}

pub fn running() -> bool {
    let in_use = ERROR_SHARING_VIOLATION.0 as i32;
    lock().is_err_and(|e| e.raw_os_error() == Some(in_use))
}

/// Tells one build of the app from another, so an update never leaves an old player running.
fn build() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let made = std::fs::metadata(&exe).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    format!("{} {}", made.unwrap_or_default().as_millis(), exe.display())
}

fn send(message: u32) {
    let title = wide(store::dir());
    unsafe {
        if let Ok(w) = FindWindowW(CLASS, PCWSTR(title.as_ptr())) {
            let _ = PostMessageW(Some(w), message, WPARAM(0), LPARAM(0));
        }
    }
}

/// Stops the player and waits for it to go.
pub fn stop() {
    send(WM_CLOSE);
    for _ in 0..40 {
        if !running() {
            return;
        }
        std::thread::sleep(ms(50));
    }
}

/// Stops a player that belongs to another build.
pub fn retire_old() {
    let note = std::fs::read_to_string(store::dir().join("player.lock")).unwrap_or_default();
    if running() && note.split_once(' ').is_some_and(|(_, made)| made != build()) {
        stop();
    }
}

/// Tells a running player to read the list again.
pub fn nudge() {
    send(CHANGED);
}

pub fn run() {
    // Only one player at a time. Someone may be looking at the lock just now, so ask more than once.
    let Some(mut held) = (0..5).find_map(|n| {
        std::thread::sleep(ms(n * 40));
        lock().ok()
    }) else {
        return;
    };
    let _ = held.set_len(0).and_then(|_| write!(held, "{} {}", std::process::id(), build()));
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let me: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(heard), hInstance: me, lpszClassName: CLASS, ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(quiet), hInstance: me, lpszClassName: STICKER, ..Default::default() });
        let title = wide(store::dir());
        // Never shown. It only listens, and it exists before the list is read, so no change is missed.
        let ears = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, PCWSTR(title.as_ptr()), WS_POPUP, 0, 0, 0, 0, None, None, Some(me), None);
        if ears.is_err() {
            return;
        }
    }
    let now = Instant::now();
    let mut p = Player {
        desk: None,
        icons: Vec::new(),
        sheets: HashMap::new(),
        size: (0, 0),
        hand: Hand::Up,
        last: now,
        look: now,
        refresh: now + ms(15000),
        reload: Some(now),
        loud: std::env::var_os("SLAPFOLD_LOUD").is_some(),
    };
    // Ordinary timers only tick 64 times a second, which makes 24 frames a second stutter.
    let timer = unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0) }.ok();
    while !QUIT.load(Relaxed) {
        let sleep = p.turn();
        unsafe {
            let set = timer.filter(|t| SetWaitableTimer(*t, &-(sleep.as_nanos() as i64 / 100), 0, None, None, false).is_ok());
            let wait = if set.is_some() { INFINITE } else { sleep.as_millis() as u32 + 1 };
            // Only messages, not mouse or keys: belonging to the desktop means Explorer's would wake us too.
            MsgWaitForMultipleObjectsEx(set.as_ref().map(std::slice::from_ref), wait, QS_POSTMESSAGE | QS_SENDMESSAGE, Default::default());
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
    }
    drop(p);
    drop(held);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::{named, Studio};

    fn layers(n: usize) -> (Vec<u8>, Weave, Vec<u8>) {
        let (mut s, look) = (Studio::default(), named("foil").unwrap());
        s.open(include_bytes!("../../icons/icon.png")).unwrap();
        let still = bgra(&s.paint(&look, crate::look::FULL, 0.0).unwrap(), n);
        let l = s.shape().unwrap().resized(256).layers(&look);
        let weave = Weave::new(&bgra(&l.under, n), &bgra(&l.mask, n), &bgra(&l.over, n));
        let mut out = vec![0; n * n * 4];
        weave.draw(&Sheet::new(&look.foil, 1, n).px[..n * n * 4], &mut out);
        (still, weave, out)
    }

    /// The moving sticker lies on top of the still one, so its first frame has to look the same.
    #[test]
    fn the_first_frame_matches_the_still_icon() {
        for n in [48, 96] {
            let (still, _, first) = layers(n);
            let gap = still.iter().zip(&first).map(|(a, b)| a.abs_diff(*b) as f32).sum::<f32>() / still.len() as f32;
            assert!(gap < 2.5, "{gap} at {n}");
        }
    }

    #[test]
    fn finds_an_icon_on_a_busy_wallpaper() {
        let n = 48;
        let (still, _, _) = layers(n);
        let side = n * 2;
        let mut screen: Vec<u8> = (0..side * side * 4).map(|i| (i * 7919 % 251) as u8).collect();
        let to = (19, 31);
        for i in 0..n * n {
            let at = ((to.1 + i / n) * side + to.0 + i % n) * 4;
            let clear = 255 - still[i * 4 + 3] as u32;
            (0..3).for_each(|c| screen[at + c] = (still[i * 4 + c] as u32 + screen[at + c] as u32 * clear / 255) as u8);
        }
        let solid = solid(&still, n);
        let all = (0..=n).flat_map(|j| (0..=n).map(move |i| (i, j)));
        let best = all.map(|at| (gap(&screen, side, at, &solid), at)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
        assert_eq!(best.1, to);
        assert!(best.0 < 1.0);
    }

    #[test]
    fn finds_the_desktop() {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap() };
        // Build machines may have no desktop at all, so this only checks a desktop that is there.
        if let Ok(d) = Desk::find() {
            assert!(d.alive() && d.size().is_some());
        }
    }
}
