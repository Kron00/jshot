//! Keeps jshot up to date from its GitHub releases.
//!
//! A few times a day jshot asks GitHub for the latest release. A newer one is
//! downloaded and checked against jshot's own code signature. As soon as nothing
//! of jshot is open, or when it quits, the new version takes the old one's place.
//! Not earlier: macOS stops a running app from capturing once its files change.
//!
//! `curl` and `ditto` do the heavy lifting. Both ship with macOS, and as separate
//! processes they add nothing to the memory of an app that is idle all day.
//!
//! GitHub hides the releases of a private repository. If the GitHub CLI (`gh`) is
//! there and signed in, it fetches them instead. jshot never sees that login.

use super::{app, sys, ui};
use block2::RcBlock;
use jshot_core::update::{self, Update};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSApplication;
use objc2_core_foundation::{CFRetained, CFURL};
use objc2_foundation::{NSBundle, NSDictionary, NSString, NSTimer};
use objc2_security::*;
use std::cell::RefCell;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{NonNull, null_mut};

const REPO: &str = "Kron00/jshot";
const LATEST: &str = "https://api.github.com/repos/Kron00/jshot/releases/latest";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const HOURS: f64 = 3600.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Not checked since jshot started.
    Unknown,
    Checking,
    UpToDate,
    /// Downloaded and checked. Takes over at the next quiet moment.
    Ready(String),
    Failed(String),
}

thread_local! {
    static STATUS: RefCell<Status> = const { RefCell::new(Status::Unknown) };
    static READY: RefCell<Option<Download>> = const { RefCell::new(None) };
}

pub fn status() -> Status {
    STATUS.with_borrow(Status::clone)
}

fn set_status(mtm: MainThreadMarker, s: Status) {
    STATUS.set(s);
    ui::settings::refresh(mtm);
}

/// Checks soon after launch, then every six hours.
pub fn start() {
    let automatic = |mtm| {
        if app::settings().auto_update {
            check(mtm);
        }
    };
    every(20.0, false, automatic);
    every(6.0 * HOURS, true, automatic);
}

fn every(seconds: f64, repeats: bool, f: impl Fn(MainThreadMarker) + 'static) {
    let block = RcBlock::new(move |_: NonNull<NSTimer>| f(MainThreadMarker::new().unwrap()));
    // Safety: the timer is made, and fires, on the main thread.
    let timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(seconds, repeats, &block) };
    // Lets macOS join this with other work instead of waking up for it.
    timer.setTolerance(seconds / 10.0);
}

/// Checks now, whatever the settings say. Ends in `ui::settings::refresh`.
pub fn check(mtm: MainThreadMarker) {
    if matches!(status(), Status::Checking | Status::Ready(_)) {
        return;
    }
    set_status(mtm, Status::Checking);
    sys::in_background(download_latest, move |r| match r {
        Ok(Some(d)) => {
            set_status(mtm, Status::Ready(d.version.clone()));
            READY.set(Some(d));
            install_when_idle(mtm);
        }
        Ok(None) => set_status(mtm, Status::UpToDate),
        Err(e) => set_status(mtm, Status::Failed(e)),
    });
}

fn install_when_idle(mtm: MainThreadMarker) {
    if app::is_idle() {
        return install(mtm);
    }
    every(30.0, false, install_when_idle);
}

/// Puts the downloaded version in place and starts it.
pub fn install(mtm: MainThreadMarker) {
    match READY.take().map(Download::install) {
        Some(Ok(())) => restart(mtm),
        Some(Err(e)) => set_status(mtm, Status::Failed(e)),
        None => {}
    }
}

/// jshot is quitting. The next start is the new version.
pub fn finish() {
    if let Some(d) = READY.take() {
        let _ = d.install();
    }
}

/// `jshot --update`: the same at once, for testing. Not while jshot is running.
pub fn run_once() -> i32 {
    let updated = download_latest().and_then(|d| {
        let Some(d) = d else { return Ok(None) };
        let version = d.version.clone();
        d.install().map(|()| Some(version))
    });
    match updated {
        Ok(Some(v)) => println!("updated from {VERSION} to {v}"),
        Ok(None) => println!("{VERSION} is the latest version"),
        Err(e) => {
            eprintln!("jshot: {e}");
            return 1;
        }
    }
    0
}

/// Quits, and starts whatever is now in jshot's place.
pub fn restart(mtm: MainThreadMarker) {
    if let Ok(app) = bundle() {
        relaunch(mtm, &app, &[]);
    }
}

/// Quits, and starts `app`. Returns whether that is under way.
pub fn relaunch(mtm: MainThreadMarker, app: &Path, args: &[&str]) -> bool {
    // Right after jshot quits, macOS may still refuse to open it (error -600).
    let script = "while kill -0 $0 2>/dev/null; do sleep 0.1; done; \
                  for i in 1 2 3 4 5; do open \"$@\" && break; sleep 1; done";
    let pid = std::process::id().to_string();
    let mut sh = Command::new("/bin/sh");
    sh.args(["-c", script, &pid]).arg(app);
    if !args.is_empty() {
        sh.arg("--args").args(args);
    }
    let started = sh.spawn().is_ok();
    if started {
        NSApplication::sharedApplication(mtm).terminate(None);
    }
    started
}

// ---- Installing ----------------------------------------------------------

pub fn bundle() -> Result<PathBuf, String> {
    let path = PathBuf::from(NSBundle::mainBundle().bundlePath().to_string());
    if path.extension().is_some_and(|e| e == "app") { Ok(path) } else { Err("jshot is not running as an app".into()) }
}

/// A newer jshot that has been checked and only needs to be put in place.
struct Download {
    version: String,
    fresh: PathBuf,
    app: PathBuf,
    /// Removes what is left, by then the old version.
    _stage: Stage,
}

impl Download {
    fn install(self) -> Result<(), String> {
        swap(&self.fresh, &self.app)
    }
}

/// Returns `None` if this is the latest version.
fn download_latest() -> Result<Option<Download>, String> {
    let app = bundle()?;
    // For testing the updater against a local server.
    let feed = std::env::var("JSHOT_UPDATE_FEED").unwrap_or_else(|_| LATEST.into());
    let latest = format!("repos/{REPO}/releases/latest");
    let json = curl(&feed, None)
        .or_else(|e| gh_instead(&feed, e, &["api", &latest]))
        .map_err(|_| "could not get the latest version from GitHub")?;
    let Some(update) = update::newer(&json, VERSION)? else { return Ok(None) };
    // Next to the app, so that swapping the two is one atomic rename.
    let stage = Stage::new(app.parent().unwrap_or(Path::new("/")))?;
    let fresh = download(&update, &stage.0)?;
    verify(&fresh, &update)?;
    Ok(Some(Download { version: update.version.to_string(), fresh, app, _stage: stage }))
}

/// A hidden folder that is removed again, whatever happens.
pub struct Stage(pub PathBuf);

impl Stage {
    pub fn new(parent: &Path) -> Result<Stage, String> {
        let dir = parent.join(".jshot-update");
        // Left behind if jshot was killed while an update was waiting.
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).map_err(|e| format!("cannot write to {}: {e}", parent.display()))?;
        Ok(Stage(dir))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn run(c: &mut Command) -> Result<Vec<u8>, String> {
    let out = c.output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let error = String::from_utf8_lossy(&out.stderr);
    Err(error.lines().last().unwrap_or("the update failed").trim().into())
}

fn curl(url: &str, to: Option<&Path>) -> Result<String, String> {
    let mut c = Command::new("/usr/bin/curl");
    c.args(["--fail", "--silent", "--show-error", "--location", "--retry", "2", "--max-time", "300"]);
    c.args(["--user-agent", concat!("jshot/", env!("CARGO_PKG_VERSION"))]);
    if let Some(file) = to {
        c.arg("--output").arg(file);
    }
    run(c.arg("--").arg(url)).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// Asks the GitHub CLI for what `curl` could not find. GitHub answers 404 for a
/// private repository, so with a public one this never runs.
fn gh_instead(url: &str, error: String, args: &[&str]) -> Result<String, String> {
    // Apps do not get the shell's PATH.
    let gh = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh"].into_iter().find(|p| Path::new(p).exists());
    match gh {
        Some(gh) if error.contains("error: 404") && url.contains(REPO) => {
            run(Command::new(gh).args(args)).map(|out| String::from_utf8_lossy(&out).into_owned())
        }
        _ => Err(error),
    }
}

fn download(update: &Update, dir: &Path) -> Result<PathBuf, String> {
    let zip = dir.join(update::ASSET);
    curl(&update.url, Some(&zip)).or_else(|e| {
        let (tag, to) = (format!("v{}", update.version), zip.to_string_lossy());
        let args =
            ["release", "download", &tag, "--repo", REPO, "--pattern", update::ASSET, "--clobber", "--output", &to];
        gh_instead(&update.url, e, &args)
    })?;
    run(Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(&zip).arg(dir))?;
    Ok(dir.join("jshot.app"))
}

/// Accepts the download only if it is signed by whoever signed this copy, has
/// not been changed since, and is the version it claims to be.
fn verify(fresh: &Path, update: &Update) -> Result<(), String> {
    let refused = || "the download is not signed by the makers of jshot, so it was not installed".to_string();
    unsafe {
        let mut code: *mut SecCode = null_mut();
        SecCode::copy_self(SecCSFlags::empty(), NonNull::from(&mut code));
        let me = CFRetained::from_raw(NonNull::new(code).ok_or_else(refused)?);
        let mut requirement: *mut SecRequirement = null_mut();
        // Documented to take a SecCode where a SecStaticCode is expected.
        let me = &*(&raw const *me).cast::<SecStaticCode>();
        SecCode::copy_designated_requirement(me, SecCSFlags::empty(), NonNull::from(&mut requirement));
        let requirement = CFRetained::from_raw(NonNull::new(requirement).ok_or_else(refused)?);

        let url = CFURL::from_directory_path(fresh).ok_or_else(refused)?;
        let mut code: *const SecStaticCode = null_mut();
        SecStaticCode::create_with_path(&url, SecCSFlags::empty(), NonNull::from(&mut code));
        let code = CFRetained::from_raw(NonNull::new(code.cast_mut()).ok_or_else(refused)?);
        let strict = SecCSFlags(kSecCSCheckAllArchitectures | kSecCSStrictValidate | kSecCSCheckNestedCode);
        if code.check_validity(strict, Some(&requirement)) != 0 {
            return Err(refused());
        }
    }
    if info(fresh, "CFBundleShortVersionString") != Some(update.version.to_string()) {
        return Err("the download is not the version it claims to be".into());
    }
    Ok(())
}

/// Reads a text from an app's Info.plist.
pub fn info(app: &Path, key: &str) -> Option<String> {
    let plist = NSString::from_str(&app.join("Contents/Info.plist").to_string_lossy());
    #[allow(deprecated)]
    let info: Option<Retained<NSDictionary<NSString, AnyObject>>> =
        unsafe { NSDictionary::dictionaryWithContentsOfFile(&plist) };
    let text = info?.objectForKey(&NSString::from_str(key))?.downcast::<NSString>().ok()?;
    Some(text.to_string())
}

/// Exchanges the two apps in one step, so there is always a working jshot.
pub fn swap(fresh: &Path, app: &Path) -> Result<(), String> {
    let c = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|e| e.to_string());
    let (a, b) = (c(fresh)?, c(app)?);
    if unsafe { libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(format!("cannot replace {}: {}", app.display(), std::io::Error::last_os_error()));
    }
    Ok(())
}
