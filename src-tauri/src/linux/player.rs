//! Plays moving foil over folders on the Linux desktops that allow it: Cinnamon and MATE, on X11.
//!
//! Their file managers can't animate icons and don't say where they are. So the player looks for the
//! stickers in the desktop's own picture, and puts a small see-through window that ignores the mouse
//! on each one. It looks again whenever the desktop changes, and sleeps when nothing can be seen.

use super::find::{Mark, ALIKE};
use crate::frames::{bgra, Sheet, Weave};
use crate::store::{self, Entry, Store};
use std::collections::HashMap;
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::damage::{self, ConnectionExt as _};
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// The sizes desktop icons come in, the most common ones first. Sharp screens use the doubled ones.
const SIZES: [usize; 9] = [48, 64, 96, 32, 72, 24, 128, 192, 144];

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST_STACKING,
        _NET_CURRENT_DESKTOP,
        _NET_WM_DESKTOP,
        _NET_WM_NAME,
        _NET_WM_OPAQUE_REGION,
        _NET_WM_STATE,
        _NET_WM_STATE_BELOW,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_SKIP_PAGER,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_STICKY,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DESKTOP,
        _NET_WM_WINDOW_TYPE_DOCK,
        UTF8_STRING,
    }
}

type Res<T> = Result<T, Box<dyn std::error::Error>>;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    fn holds(&self, r: &Rect) -> bool {
        self.x <= r.x && self.y <= r.y && self.x + self.w >= r.x + r.w && self.y + self.h >= r.y + r.h
    }

    fn meets(&self, r: &Rect) -> bool {
        self.x < r.x + r.w && r.x < self.x + self.w && self.y < r.y + r.h && r.y < self.y + self.h
    }
}

// ---------------------------------------------------------------- the screen

struct X {
    c: RustConnection,
    root: Window,
    a: Atoms,
    /// A kind of window that can be see-through.
    visual: Visualid,
    colors: Colormap,
}

/// A window with desktop icons in it. Cinnamon has one for each screen.
struct Desk {
    window: Window,
    at: Rect,
    damage: damage::Damage,
}

impl X {
    fn new() -> Res<X> {
        let (c, n) = x11rb::connect(None)?;
        let a = Atoms::new(&c)?.reply()?;
        let screen = &c.setup().roots[n];
        let clear = screen.allowed_depths.iter().filter(|d| d.depth == 32).flat_map(|d| &d.visuals);
        let visual = clear.clone().find(|v| v.class == VisualClass::TRUE_COLOR).ok_or("nothing can be see-through here")?.visual_id;
        let (root, colors) = (screen.root, c.generate_id()?);
        // Without this, see-through windows would be black.
        let mixer = c.intern_atom(false, format!("_NET_WM_CM_S{n}").as_bytes())?.reply()?.atom;
        if c.get_selection_owner(mixer)?.reply()?.owner == x11rb::NONE {
            return Err("nothing mixes the windows".into());
        }
        c.create_colormap(ColormapAlloc::NONE, colors, root, visual)?;
        c.damage_query_version(1, 1)?.reply()?;
        c.xfixes_query_version(5, 0)?.reply()?;
        Ok(X { c, root, a, visual, colors })
    }

    fn list(&self, w: Window, name: Atom) -> Vec<u32> {
        let r = self.c.get_property(false, w, name, AtomEnum::ANY, 0, 4096).ok().and_then(|r| r.reply().ok());
        r.and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
    }

    /// Where a window is on the whole screen.
    fn place(&self, w: Window) -> Res<(Rect, u8)> {
        let (g, t) = (self.c.get_geometry(w)?, self.c.translate_coordinates(w, self.root, 0, 0)?);
        let (g, t) = (g.reply()?, t.reply()?);
        Ok((Rect { x: t.dst_x as i32, y: t.dst_y as i32, w: g.width as i32, h: g.height as i32 }, g.depth))
    }

    /// The desktops of Nemo and Caja, which are the ones this is tested with.
    fn desktops(&self) -> Vec<Window> {
        let known = |w: &Window| {
            let name = self.c.get_property(false, *w, AtomEnum::WM_CLASS, AtomEnum::ANY, 0, 64).ok().and_then(|r| r.reply().ok());
            let name = name.map(|r| String::from_utf8_lossy(&r.value).to_lowercase()).unwrap_or_default();
            name.contains("nemo") || name.contains("caja")
        };
        let desktop = |w: &Window| self.list(*w, self.a._NET_WM_WINDOW_TYPE).contains(&self.a._NET_WM_WINDOW_TYPE_DESKTOP);
        self.list(self.root, self.a._NET_CLIENT_LIST_STACKING).into_iter().filter(|w| desktop(w) && known(w)).collect()
    }

    /// Follows a desktop window from now on.
    fn follow(&self, window: Window) -> Res<Desk> {
        let damage = self.c.generate_id()?;
        self.c.damage_create(damage, window, damage::ReportLevel::BOUNDING_BOX)?.check()?;
        self.c.change_window_attributes(window, &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY))?;
        Ok(Desk { window, at: self.place(window)?.0, damage })
    }

    /// The desktop's own picture of itself, whatever lies on top of it.
    fn picture(&self, w: Window, x: i32, y: i32, width: i32, height: i32) -> Res<Vec<u8>> {
        Ok(self.c.get_image(ImageFormat::Z_PIXMAP, w, x as i16, y as i16, width as u16, height as u16, !0)?.reply()?.data)
    }

    /// The places where a window hides what is behind it.
    fn covers(&self, ours: &[Window]) -> Vec<Rect> {
        let now = self.list(self.root, self.a._NET_CURRENT_DESKTOP).first().copied();
        let mut out = Vec::new();
        for w in self.list(self.root, self.a._NET_CLIENT_LIST_STACKING) {
            if ours.contains(&w) || self.list(w, self.a._NET_WM_WINDOW_TYPE).contains(&self.a._NET_WM_WINDOW_TYPE_DESKTOP) {
                continue;
            }
            let elsewhere = self.list(w, self.a._NET_WM_DESKTOP).first().is_some_and(|d| *d != !0 && now.is_some_and(|n| n != *d));
            let shown = self.c.get_window_attributes(w).ok().and_then(|r| r.reply().ok()).is_some_and(|r| r.map_state == MapState::VIEWABLE);
            if elsewhere || !shown || self.list(w, self.a._NET_WM_STATE).contains(&self.a._NET_WM_STATE_HIDDEN) {
                continue;
            }
            let Ok((at, depth)) = self.place(w) else { continue };
            if depth != 32 {
                out.push(at);
            } else {
                // Windows with see-through parts say which parts are not.
                let solid = self.list(w, self.a._NET_WM_OPAQUE_REGION);
                let part = |r: &[u32]| Rect { x: at.x + r[0] as i32, y: at.y + r[1] as i32, w: r[2] as i32, h: r[3] as i32 };
                out.extend(solid.chunks_exact(4).map(part));
            }
        }
        out
    }

    /// A small window that lies right above the desktop and lets every click through.
    fn glass(&self, n: usize) -> Res<(Window, Gcontext)> {
        let (c, a, w, gc) = (&self.c, &self.a, self.c.generate_id()?, self.c.generate_id()?);
        let look = CreateWindowAux::new().background_pixel(0).border_pixel(0).colormap(self.colors).event_mask(EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY);
        c.create_window(32, w, self.root, -(n as i16) * 2, 0, n as u16, n as u16, 0, WindowClass::INPUT_OUTPUT, self.visual, &look)?;
        c.change_property32(PropMode::REPLACE, w, a._NET_WM_WINDOW_TYPE, AtomEnum::ATOM, &[a._NET_WM_WINDOW_TYPE_DOCK])?;
        let state = [a._NET_WM_STATE_BELOW, a._NET_WM_STATE_STICKY, a._NET_WM_STATE_SKIP_TASKBAR, a._NET_WM_STATE_SKIP_PAGER];
        c.change_property32(PropMode::REPLACE, w, a._NET_WM_STATE, AtomEnum::ATOM, &state)?;
        c.change_property8(PropMode::REPLACE, w, AtomEnum::WM_CLASS, AtomEnum::STRING, b"slapfold-sticker\0Slapfold\0")?;
        c.change_property8(PropMode::REPLACE, w, a._NET_WM_NAME, a.UTF8_STRING, b"Slapfold sticker")?;
        // "Put me exactly here" and "never give me the keyboard".
        let mut hints = [0; 18];
        hints[0] = 1 | 4;
        c.change_property32(PropMode::REPLACE, w, AtomEnum::WM_NORMAL_HINTS, AtomEnum::WM_SIZE_HINTS, &hints)?;
        c.change_property32(PropMode::REPLACE, w, AtomEnum::WM_HINTS, AtomEnum::WM_HINTS, &[1, 0, 0, 0, 0, 0, 0, 0, 0])?;
        c.shape_rectangles(shape::SO::SET, shape::SK::INPUT, ClipOrdering::UNSORTED, w, 0, 0, &[])?;
        c.create_gc(gc, w, &CreateGCAux::new())?;
        Ok((w, gc))
    }
}

// ---------------------------------------------------------------- one folder

struct Icon {
    id: String,
    fps: u32,
    mark: Mark,
    sheet: Rc<Sheet>,
    weave: Weave,
    canvas: Vec<u8>,
    window: Window,
    gc: Gcontext,
    mapped: bool,
    /// Which desktop it was found on, and where on the whole screen.
    at: Option<(Window, Rect)>,
    /// The window has arrived there.
    there: bool,
    seen: bool,
    since: Instant,
    frame: usize,
}

impl Icon {
    fn new(x: &X, e: &Entry, files: &std::path::Path, mark: Mark, sheet: Rc<Sheet>) -> Res<Icon> {
        let n = mark.n;
        let open = |name: &str| image::open(files.join(format!("{name}.png"))).map(|i| bgra(&i.into_rgba8(), n));
        let weave = Weave::new(&open("under")?, &open("mask")?, &open("over")?);
        let (window, gc) = x.glass(n)?;
        let canvas = vec![0; n * n * 4];
        let fps = e.fps.unwrap_or(24).clamp(1, 60);
        Ok(Icon { id: e.id.clone(), fps, mark, sheet, weave, canvas, window, gc, mapped: false, at: None, there: false, seen: false, since: Instant::now(), frame: usize::MAX })
    }

    /// Moves the window to where the sticker was found.
    fn go(&mut self, x: &X, desk: Window, to: Rect) -> Res<()> {
        if self.at == Some((desk, to)) {
            return Ok(());
        }
        (self.at, self.there, self.frame) = (Some((desk, to)), false, usize::MAX);
        x.c.configure_window(self.window, &ConfigureWindowAux::new().x(to.x).y(to.y))?;
        if !std::mem::replace(&mut self.mapped, true) {
            x.c.map_window(self.window)?;
        }
        self.arrive(x)
    }

    /// Window managers take a moment to move a window, and nothing may be drawn in the wrong place.
    fn arrive(&mut self, x: &X) -> Res<()> {
        if let (Some((_, to)), false) = (self.at, self.there) {
            self.there = x.place(self.window)?.0 == to;
            // From the first frame, because that is what the still icon underneath looks like.
            (self.since, self.frame) = (Instant::now(), usize::MAX);
        }
        Ok(())
    }

    /// The sticker isn't where it was. Its window turns see-through at once.
    fn lose(&mut self, x: &X) -> Res<()> {
        self.at = None;
        self.frame = usize::MAX;
        x.c.clear_area(false, self.window, 0, 0, 0, 0)?;
        Ok(())
    }

    /// Draws the frame for this moment, if it isn't on screen already. Returns when it is needed next.
    fn step(&mut self, x: &X, now: Instant) -> Res<Option<Duration>> {
        if !(self.seen && self.there && self.at.is_some()) {
            return Ok(None);
        }
        let run = now.saturating_duration_since(self.since).as_secs_f64() * self.fps as f64;
        let frame = run as usize % self.sheet.frames;
        if frame != self.frame {
            self.frame = frame;
            let (n, size) = (self.mark.n as u16, self.canvas.len());
            self.weave.draw(&self.sheet.px[frame * size..][..size], &mut self.canvas);
            x.c.put_image(ImageFormat::Z_PIXMAP, self.window, self.gc, n, n, 0, 0, 0, 32, &self.canvas)?;
        }
        Ok(Some(Duration::from_secs_f64((1.0 - run.fract()) / self.fps as f64)))
    }
}

// ---------------------------------------------------------------- the player

struct Player {
    x: X,
    desks: Vec<Desk>,
    icons: Vec<Icon>,
    sheets: HashMap<String, Rc<Sheet>>,
    /// The size of the icons. Nobody says what it is, so it is found out by trying.
    n: usize,
    /// How many searches in a row found nothing at all.
    gone: u32,
    /// When to read the list, search for stickers, and check what is covered.
    reload: Option<Instant>,
    search: Option<Instant>,
    look: Option<Instant>,
    /// Not before this, so a busy desktop doesn't keep the player busy too.
    rested: Instant,
    mend: Instant,
    mended: Instant,
    loud: bool,
}

fn sooner(a: &mut Option<Instant>, b: Instant) {
    *a = Some(a.map_or(b, |a| a.min(b)));
}

impl Player {
    fn say(&self, s: impl FnOnce() -> String) {
        if self.loud {
            println!("{}", s());
        }
    }

    /// Finds the desktops again. True if there are any.
    fn find_desks(&mut self) -> Res<bool> {
        for d in self.desks.drain(..) {
            let _ = self.x.c.damage_destroy(d.damage);
        }
        self.desks = self.x.desktops().into_iter().filter_map(|w| self.x.follow(w).ok()).collect();
        self.say(|| format!("{} desktops", self.desks.len()));
        Ok(!self.desks.is_empty())
    }

    /// Matches the windows to the saved list. Returns false once nothing moves any more.
    fn read_list(&mut self) -> Res<bool> {
        let Ok(s) = Store::open() else { return Ok(true) };
        let want: Vec<&Entry> = s.list.folders.iter().filter(|e| e.moves() && !e.off()).collect();
        if want.is_empty() {
            return Ok(false);
        }
        let now = Instant::now();
        if self.desks.is_empty() && !self.find_desks()? {
            return Ok(true);
        }
        let mut pictures = HashMap::new();
        for e in want.iter().filter(|e| self.n == 0 || !self.icons.iter().any(|i| i.id == e.id)) {
            if let Ok(i) = image::open(s.files(&e.id).join("icon.png")) {
                pictures.insert(&e.id, i.into_rgba8());
            }
        }
        if self.n == 0 {
            let all: Vec<_> = self.desks.iter().filter_map(|d| Some((d.at, self.x.picture(d.window, 0, 0, d.at.w, d.at.h).ok()?))).collect();
            let there = |n: &&usize| {
                pictures.values().any(|i| {
                    let mark = Mark::new(i, **n);
                    all.iter().any(|(at, px)| !mark.find(px, at.w as usize, at.h as usize).is_empty())
                })
            };
            self.n = SIZES.iter().find(there).copied().unwrap_or(0);
            self.say(|| format!("icons are {} px wide, after {:?}", self.n, now.elapsed()));
            if self.n == 0 {
                // They aren't drawn yet, or the desktop shows no icons. The next change is a reason to look again.
                self.rested = Instant::now() + now.elapsed() * 10;
                return Ok(true);
            }
        }
        let n = self.n;
        let mut old = std::mem::take(&mut self.icons);
        let mut sheets = HashMap::new();
        for e in want {
            let fps = e.fps.unwrap_or(24).clamp(1, 60);
            let name = format!("{fps} {n} {}", serde_json::to_string(&e.look.foil)?);
            let kept = self.sheets.get(&name).cloned();
            let sheet = sheets.entry(name).or_insert_with(|| kept.unwrap_or_else(|| Rc::new(Sheet::new(&e.look.foil, fps, n)))).clone();
            match old.iter().position(|i| i.id == e.id) {
                Some(i) => self.icons.push(old.swap_remove(i)),
                None => {
                    let Some(picture) = pictures.get(&e.id) else { continue };
                    match Icon::new(&self.x, e, &s.files(&e.id), Mark::new(picture, n), sheet) {
                        Ok(i) => self.icons.push(i),
                        Err(e) => self.say(|| format!("couldn't be read: {e}")),
                    }
                }
            }
        }
        for i in old {
            self.x.c.destroy_window(i.window)?;
        }
        self.sheets = sheets;
        // The pictures were big, and the memory they took isn't given back by itself.
        #[cfg(target_env = "gnu")]
        unsafe { libc::malloc_trim(0) };
        self.search = Some(Instant::now());
        self.say(|| format!("{} moving, {} sets of frames, {n} px", self.icons.len(), self.sheets.len()));
        Ok(true)
    }

    /// Looks for the stickers whose place isn't known.
    fn find_icons(&mut self) -> Res<()> {
        let now = Instant::now();
        let mut found = Vec::new();
        for d in &self.desks {
            let (w, h) = (d.at.w, d.at.h);
            let Ok(px) = self.x.picture(d.window, 0, 0, w, h) else { continue };
            for (i, icon) in self.icons.iter().enumerate().filter(|(_, i)| i.at.is_none()) {
                let n = icon.mark.n as i32;
                let all = icon.mark.find(&px, w as usize, h as usize).into_iter();
                found.extend(all.map(|(like, (x, y))| (like, i, d.window, Rect { x: d.at.x + x as i32, y: d.at.y + y as i32, w: n, h: n })));
            }
        }
        // The best matches first, and never two on the same spot.
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (like, i, desk, at) in found {
            let taken = self.icons.iter().any(|i| i.at.is_some_and(|(_, r)| (r.x - at.x).abs().max((r.y - at.y).abs()) < at.w / 2));
            if !taken && self.icons[i].at.is_none() {
                self.icons[i].go(&self.x, desk, at)?;
                self.say(|| format!("{} is at {},{} ({like:.3})", self.icons[i].id, at.x, at.y));
            }
        }
        self.look = Some(Instant::now());
        self.rested = Instant::now() + (now.elapsed() * 5).max(ms(60));
        // Perhaps something wiped it.
        if self.icons.iter().any(|i| i.at.is_none()) {
            self.mend = self.mend.min((now + ms(2000)).max(self.mended + ms(15_000)));
        }
        // All of them gone, twice in a row: the icons must have changed their size.
        self.gone = if self.icons.iter().all(|i| i.at.is_none()) { self.gone + 1 } else { 0 };
        if self.gone == 1 {
            self.search = Some(Instant::now() + ms(500));
        } else if self.gone > 1 {
            self.forget()?;
            self.reload = Some(self.rested);
        }
        self.say(|| format!("searched for {:?}", now.elapsed()));
        Ok(())
    }

    fn forget(&mut self) -> Res<()> {
        for i in self.icons.drain(..) {
            self.x.c.destroy_window(i.window)?;
        }
        (self.n, self.gone, self.search) = (0, 0, None);
        Ok(())
    }

    /// Something on a desktop was drawn again. Stickers in that part may have gone elsewhere.
    fn changed(&mut self, window: Window, part: Rect) -> Res<()> {
        let Some(d) = self.desks.iter().find(|d| d.window == window) else { return Ok(()) };
        let part = Rect { x: part.x + d.at.x, y: part.y + d.at.y, ..part };
        for i in &mut self.icons {
            let Some((_, r)) = i.at.filter(|(w, r)| *w == window && r.meets(&part)) else { continue };
            let px = self.x.picture(window, r.x - d.at.x, r.y - d.at.y, r.w, r.h);
            if !px.is_ok_and(|px| i.mark.likeness(&px, i.mark.n, (0, 0)) > ALIKE) {
                i.lose(&self.x)?;
            }
        }
        if self.icons.iter().any(|i| i.at.is_none()) {
            sooner(&mut self.search, Instant::now().max(self.rested));
        }
        if self.n == 0 {
            sooner(&mut self.reload, (Instant::now() + ms(200)).max(self.rested));
        }
        Ok(())
    }

    /// Checks which stickers are covered. Those stand still, which nobody can see.
    fn look_around(&mut self) {
        let ours: Vec<Window> = self.icons.iter().map(|i| i.window).collect();
        let covers = self.x.covers(&ours);
        for i in &mut self.icons {
            let seen = i.at.is_some_and(|(_, r)| !covers.iter().any(|c| c.holds(&r)));
            if self.loud && seen != i.seen {
                println!("{} is {}", i.id, if seen { "in view" } else { "covered" });
            }
            i.seen = seen;
        }
    }

    fn event(&mut self, e: Event) -> Res<()> {
        let soon = Instant::now() + ms(150);
        match e {
            Event::DamageNotify(e) => {
                self.x.c.damage_subtract(e.damage, x11rb::NONE, x11rb::NONE)?;
                let a = e.area;
                self.changed(e.drawable, Rect { x: a.x as i32, y: a.y as i32, w: a.width as i32, h: a.height as i32 })?;
            }
            Event::ConfigureNotify(e) => {
                if let Some(i) = self.icons.iter_mut().find(|i| i.window == e.window) {
                    i.arrive(&self.x)?;
                } else if let Some(d) = self.desks.iter().find(|d| d.window == e.window) {
                    if self.x.place(d.window).map_or(true, |p| p.0 != d.at) {
                        self.lost_desk(soon)?;
                    }
                } else {
                    sooner(&mut self.look, soon);
                }
            }
            Event::MapNotify(e) if self.icons.iter().any(|i| i.window == e.window) => {
                self.icons.iter_mut().filter(|i| i.window == e.window).try_for_each(|i| i.arrive(&self.x))?;
            }
            Event::DestroyNotify(e) if self.desks.iter().any(|d| d.window == e.window) => self.lost_desk(soon)?,
            Event::Expose(e) => self.icons.iter_mut().filter(|i| i.window == e.window).for_each(|i| i.frame = usize::MAX),
            Event::PropertyNotify(e) if e.atom == self.x.a._NET_CLIENT_LIST_STACKING => {
                sooner(&mut self.look, soon);
                if self.desks.is_empty() || self.x.desktops().len() != self.desks.len() {
                    self.lost_desk(soon)?;
                }
            }
            Event::PropertyNotify(e) if e.atom == self.x.a._NET_CURRENT_DESKTOP => sooner(&mut self.look, soon),
            Event::MapNotify(_) | Event::UnmapNotify(_) => sooner(&mut self.look, soon),
            _ => {}
        }
        Ok(())
    }

    fn lost_desk(&mut self, again: Instant) -> Res<()> {
        self.forget()?;
        self.desks.clear();
        sooner(&mut self.reload, again);
        Ok(())
    }

    /// Plays until there is nothing left to move.
    fn play(&mut self) -> Res<()> {
        let list = watch(&store::dir());
        let born = Instant::now();
        let due = |t: &mut Option<Instant>| t.take_if(|t| *t <= Instant::now()).is_some();
        loop {
            while let Some(e) = self.x.c.poll_for_event()? {
                self.event(e)?;
            }
            if due(&mut self.reload) && !self.read_list()? {
                return Ok(());
            }
            // At login, the desktop may take a while to appear. After that, there won't be one.
            if self.desks.is_empty() && born.elapsed() > ms(120_000) {
                return Ok(());
            }
            if due(&mut self.search) {
                self.find_icons()?;
            }
            if due(&mut self.look) {
                self.look_around();
            }
            let now = Instant::now();
            if self.mend <= now {
                // Asking about a folder takes a moment here, so this is only done now and then.
                Store::mend(|e| e.moves());
                (self.mend, self.mended) = (now + ms(600_000), now);
            }
            let mut next = [self.reload, self.search, self.look, Some(self.mend)].into_iter().flatten().min().unwrap_or(now);
            if self.desks.is_empty() {
                next = next.min(now + ms(10_000));
            }
            for i in &mut self.icons {
                if let Some(wait) = i.step(&self.x, now)? {
                    next = next.min(now + wait);
                }
            }
            self.x.c.flush()?;
            // Something may have arrived while drawing, and waiting wouldn't notice it.
            if let Some(e) = self.x.c.poll_for_event()? {
                self.event(e)?;
                continue;
            }
            let fd = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            let mut fds = [fd(self.x.c.stream().as_raw_fd()), fd(list.as_ref().map_or(-1, |l| l.as_raw_fd()))];
            let wait = next.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000) as i32;
            unsafe { libc::poll(fds.as_mut_ptr(), 2, wait) };
            if let (true, Some(l)) = (fds[1].revents != 0, &list) {
                let mut note = [0u8; 4096];
                if unsafe { libc::read(l.as_raw_fd(), note.as_mut_ptr().cast(), note.len()) } > 0 {
                    sooner(&mut self.reload, Instant::now() + ms(100));
                }
            }
        }
    }
}

/// Wakes the player when the list of folders is saved again.
fn watch(dir: &std::path::Path) -> Option<OwnedFd> {
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
    let list = (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })?;
    (unsafe { libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_MOVED_TO) } >= 0).then_some(list)
}

fn lock_file() -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(store::dir())?;
    std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(store::dir().join("player.lock"))
}

/// True if stickers can move on this desktop.
pub fn can_move() -> bool {
    X::new().is_ok_and(|x| !x.desktops().is_empty())
}

pub fn running() -> bool {
    lock_file().is_ok_and(|f| f.try_lock().is_err())
}

/// Tells one build of the app from another, so an update never leaves an old player running.
fn build() -> String {
    let exe = super::program().unwrap_or_default();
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
        std::thread::sleep(ms(50));
    }
}

/// The player watches the list by itself.
pub fn nudge() {}

pub fn run() {
    // Only one player at a time. The lock goes away by itself when this program ends.
    let Ok(mut lock) = lock_file() else { return };
    if lock.try_lock().is_err() {
        return;
    }
    let _ = lock.set_len(0).and_then(|_| write!(lock, "{} {}", std::process::id(), build()));
    let loud = std::env::var_os("SLAPFOLD_LOUD").is_some();
    // At login, whatever mixes the windows may not be ready yet.
    let x = (0..30).find_map(|i| {
        std::thread::sleep(ms(if i == 0 { 0 } else { 1000 }));
        X::new().map_err(|e| loud.then(|| println!("no screen yet: {e}"))).ok()
    });
    let Some(x) = x else { return };
    let events = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE | EventMask::SUBSTRUCTURE_NOTIFY);
    if x.c.change_window_attributes(x.root, &events).is_err() {
        return;
    }
    let now = Instant::now();
    let mut p = Player {
        x,
        desks: Vec::new(),
        icons: Vec::new(),
        sheets: HashMap::new(),
        n: 0,
        gone: 0,
        reload: Some(now),
        search: None,
        look: None,
        rested: now,
        mend: now + ms(15_000),
        mended: now,
        loud,
    };
    if let Err(e) = p.play() {
        p.say(|| format!("stopped: {e}"));
    }
    drop(lock);
}
