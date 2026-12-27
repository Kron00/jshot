//! Gets jshot into the Applications folder.
//!
//! macOS runs a downloaded app from a read-only place until someone moves it, and
//! an app cannot be updated there. So jshot offers to move itself, and takes the
//! place of an older copy.

use super::{ui, updates};
use jshot_core::install::{Start, start};
use objc2::MainThreadMarker;
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;
use std::ffi::{CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Passed to the copy that takes over, so that it never hands over again.
const MOVED: &str = "--moved";

/// Returns true if another copy takes over. This one is then about to quit.
pub fn hand_over(mtm: MainThreadMarker) -> bool {
    let Ok(here) = updates::bundle() else { return false };
    let from = origin(&here);
    // `scripts/bundle.sh` leaves its result next to the source.
    let built_here = from.ancestors().nth(2).is_some_and(|d| d.join("Cargo.toml").exists());
    if built_here || std::env::args().any(|a| a == MOVED) {
        return false;
    }
    let folders = folders();
    let in_applications = folders.iter().any(|f| from.starts_with(f));
    if in_applications && from != here {
        // Put there without Finder, so macOS still treats it as a download.
        let cleared = updates::run(Command::new("/usr/bin/xattr").args(["-dr", "com.apple.quarantine"]).arg(&from));
        return cleared.is_ok() && updates::relaunch(mtm, &from, &[MOVED]);
    }
    let there = folders.iter().map(|f| f.join("jshot.app")).find(|a| a.exists());
    let id = updates::info(&here, "CFBundleIdentifier");
    if there.as_ref().is_some_and(|a| updates::info(a, "CFBundleIdentifier") != id) {
        return false; // some other app with our name
    }
    let version = there.as_ref().and_then(|a| updates::info(a, "CFBundleShortVersionString"));
    match (start(in_applications, env!("CARGO_PKG_VERSION"), version.as_deref()), there) {
        (Start::Here, _) => false,
        (Start::Installed, Some(there)) => updates::relaunch(mtm, &there, &[MOVED]),
        (_, there) => {
            let replaces = version.map(|v| format!(" This replaces version {v}, which is there now."));
            let text = format!("jshot can only keep itself up to date there.{}", replaces.unwrap_or_default());
            if !ui::ask(mtm, "Move jshot to your Applications folder?", &text, "Move to Applications") {
                return false;
            }
            match move_to_applications(&here, there, id.as_deref().unwrap_or_default()) {
                Ok(app) => updates::relaunch(mtm, &app, &[MOVED]),
                Err(e) => {
                    ui::alert(mtm, "jshot could not be moved", &e);
                    false
                }
            }
        }
    }
}

/// For everyone on this Mac, or only for this user.
fn folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(|h| Path::new(&h).join("Applications"));
    [Some("/Applications".into()), home].into_iter().flatten().collect()
}

/// Where the app really is, if macOS runs it from a read-only place.
fn origin(app: &Path) -> PathBuf {
    let Ok(path) = CString::new(app.as_os_str().as_bytes()) else { return app.into() };
    if !app.to_string_lossy().contains("/AppTranslocation/") {
        return app.into();
    }
    // Safety: `statfs` fills in the struct, whose names end in a zero.
    let from = unsafe {
        let mut fs: libc::statfs = std::mem::zeroed();
        if libc::statfs(path.as_ptr(), &mut fs) != 0 {
            return app.into();
        }
        CStr::from_ptr(fs.f_mntfromname.as_ptr()).to_string_lossy().into_owned()
    };
    from.into()
}

fn move_to_applications(here: &Path, there: Option<PathBuf>, id: &str) -> Result<PathBuf, String> {
    quit_others(id)?;
    let old = there.is_some();
    let (stage, app) = match there {
        Some(app) => (updates::Stage::new(app.parent().unwrap())?, app),
        None => {
            // People without an administrator account cannot write to the first one.
            let mut last = Err("there is no Applications folder".into());
            for f in folders() {
                let _ = std::fs::create_dir(&f);
                last = updates::Stage::new(&f).map(|s| (s, f.join("jshot.app")));
                if last.is_ok() {
                    break;
                }
            }
            last?
        }
    };
    let fresh = stage.0.join("jshot.app");
    // Without the download mark: whoever pressed the button has already allowed this app.
    updates::run(Command::new("/usr/bin/ditto").args(["--noextattr", "--noqtn"]).arg(here).arg(&fresh))?;
    if old {
        updates::swap(&fresh, &app)?;
    } else {
        std::fs::rename(&fresh, &app).map_err(|e| e.to_string())?;
    }
    Ok(app)
}

/// Two running copies would fight over the shortcut.
fn quit_others(id: &str) -> Result<(), String> {
    let me = std::process::id() as i32;
    let others = NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id));
    for app in others.iter().filter(|a| a.processIdentifier() != me) {
        app.terminate();
        let gone = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            // Safety: signal 0 only asks whether the process is there.
            unsafe { libc::kill(app.processIdentifier(), 0) != 0 }
        });
        if !gone {
            return Err("Another jshot is running. Quit it, then open this one again.".into());
        }
    }
    Ok(())
}
