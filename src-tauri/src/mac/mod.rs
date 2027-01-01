//! Everything that only a Mac does.

pub mod folder;
pub mod player;

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{define_class, msg_send, ClassType, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSPasteboard, NSPasteboardTypeFileURL};
use objc2_foundation::{NSString, NSURL};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

const LABEL: &str = "io.github.trouthe.slapfold.player";

fn home() -> PathBuf {
    std::env::var_os("HOME").unwrap_or_default().into()
}

/// Where the list of folders and the saved icons live.
pub fn data() -> PathBuf {
    home().join("Library/Application Support/Slapfold")
}

pub fn desktop() -> Option<PathBuf> {
    real(&home().join("Desktop"))
}

/// The full path, with links followed.
pub fn real(p: &Path) -> Option<PathBuf> {
    p.canonicalize().ok()
}

/// How a place is shown to people.
pub fn place(p: &Path) -> String {
    p.to_string_lossy().replacen(&*home().to_string_lossy(), "~", 1)
}

pub fn show(p: &Path) -> std::io::Result<()> {
    Command::new("/usr/bin/open").arg("-R").arg(p).spawn().map(|_| ())
}

/// Opens the page that lists Slapfold once macOS has asked about it.
pub fn open_permission() -> std::io::Result<()> {
    let page = "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation";
    Command::new("/usr/bin/open").arg(page).spawn().map(|_| ())
}

static CLICKED: OnceLock<Box<dyn Fn(Vec<PathBuf>) + Send + Sync>> = OnceLock::new();

define_class!(
    /// Answers "Make a folder sticker" in the menu Finder shows for pictures. Info.plist puts it there.
    #[unsafe(super(NSObject))]
    struct Menu;

    impl Menu {
        #[unsafe(method(makeSticker:userData:error:))]
        fn make_sticker(&self, board: &NSPasteboard, _data: Option<&NSString>, _error: *mut *mut NSString) {
            let items = board.pasteboardItems().map(|i| i.to_vec()).unwrap_or_default();
            let path = |u: Retained<NSString>| NSURL::URLWithString(&u)?.path().map(|p| PathBuf::from(p.to_string()));
            let paths = items.iter().filter_map(|i| i.stringForType(unsafe { NSPasteboardTypeFileURL })).filter_map(path);
            if let Some(f) = CLICKED.get() {
                f(paths.collect());
            }
        }
    }
);

/// Calls `f` with the pictures someone right-clicked.
pub fn on_right_click(f: impl Fn(Vec<PathBuf>) + Send + Sync + 'static) {
    let (Some(mtm), Ok(())) = (MainThreadMarker::new(), CLICKED.set(Box::new(f))) else { return };
    let menu: Retained<Menu> = unsafe { msg_send![Menu::class(), new] };
    unsafe { NSApplication::sharedApplication(mtm).setServicesProvider(Some(&menu)) };
    // The app doesn't keep it, and it has to last as long as the app does.
    std::mem::forget(menu);
}

pub fn open_page(url: &str) -> std::io::Result<()> {
    Command::new("/usr/bin/open").arg(url).spawn().map(|_| ())
}

/// The app as people see it, rather than the program inside it.
fn bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(Path::to_path_buf)
}

/// False when the app was opened straight from a download. macOS then runs it from a place nobody
/// can write to, and so does a disk image.
pub fn can_update() -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Some(path) = bundle().and_then(|p| std::ffi::CString::new(p.as_os_str().as_bytes()).ok()) else { return false };
    let mut disk: libc::statfs = unsafe { std::mem::zeroed() };
    unsafe { libc::statfs(path.as_ptr(), &mut disk) == 0 && disk.f_flags & libc::MNT_RDONLY as u32 == 0 }
}

/// Opens the app that is in place now. Finder's way of opening it matters: a copy started by the
/// old version would ask for permission in the old version's name.
pub fn reopen() -> std::io::Result<()> {
    let app = bundle().ok_or(std::io::ErrorKind::NotFound)?;
    let opened = Command::new("/usr/bin/open").arg("-n").arg(app).status()?;
    opened.success().then_some(()).ok_or(std::io::ErrorKind::Other.into())
}

/// Terminals already see what the app prints.
pub fn use_terminal() {}

/// True once the app sits somewhere it will still be after a restart.
pub fn settled() -> bool {
    std::env::current_exe().is_ok_and(|p| p.starts_with("/Applications") || p.starts_with(home().join("Applications")))
}

/// Starts the player at login, or stops doing so.
pub fn start_at_login(on: bool) -> std::io::Result<()> {
    let file = home().join("Library/LaunchAgents").join(format!("{LABEL}.plist"));
    if !on {
        return if file.exists() { std::fs::remove_file(file) } else { Ok(()) };
    }
    let exe = std::env::current_exe()?;
    let exe = exe.to_string_lossy().replace('&', "&amp;").replace('<', "&lt;");
    let text = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key><string>{LABEL}</string>
	<key>ProgramArguments</key><array><string>{exe}</string><string>--player</string></array>
	<key>RunAtLoad</key><true/>
	<key>ProcessType</key><string>Interactive</string>
	<key>AssociatedBundleIdentifiers</key><string>io.github.trouthe.slapfold</string>
</dict>
</plist>
"#
    );
    if std::fs::read_to_string(&file).ok().as_deref() == Some(&text) {
        return Ok(());
    }
    std::fs::create_dir_all(file.parent().unwrap_or(Path::new("/")))?;
    std::fs::write(file, text)
}

/// Starts the player on its own, so it carries on when the window closes.
pub fn start_player() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(std::env::current_exe()?);
    c.arg("--player").process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.spawn().map(|_| ())
}
