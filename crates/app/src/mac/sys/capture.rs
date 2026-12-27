//! Screen capture through ScreenCaptureKit.
//!
//! The framework only offers completion handlers. Everything here runs on a
//! worker thread and waits for them, which keeps the flow readable.

use super::{Screen, cg_rect, from_cg, image};
use block2::RcBlock;
use jshot_core::selection::Window;
use jshot_core::{Bitmap, Rect};
use objc2::AllocAnyThread;
use objc2::rc::Retained;
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType, CGRect};
use objc2_core_graphics::*;
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::*;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// Screen Recording is off for jshot.
    Permission,
    Failed(String),
}

impl Error {
    pub(super) fn new(e: *mut NSError) -> Error {
        match unsafe { e.as_ref() } {
            // SCStreamErrorUserDeclined
            Some(e) if e.code() == -3801 => Error::Permission,
            Some(e) => Error::Failed(e.localizedDescription().to_string()),
            None => Error::Failed("macOS returned no image".into()),
        }
    }
}

pub(super) struct Sent<T>(pub T);
unsafe impl<T> Send for Sent<T> {}

/// Longer than any healthy capture. Without it a stuck system service would
/// leave jshot waiting for ever.
pub(super) const TIMEOUT: Duration = Duration::from_secs(8);

pub(super) fn timed_out<E>(_: E) -> Error {
    Error::Failed("the system did not answer in time".into())
}

/// What is on screen: displays and windows.
pub struct Content(Retained<SCShareableContent>);
unsafe impl Send for Content {}
unsafe impl Sync for Content {}

impl Content {
    pub fn load() -> Result<Content, Error> {
        let (tx, rx) = sync_channel(1);
        let block = RcBlock::new(move |c: *mut SCShareableContent, e: *mut NSError| {
            let r = unsafe { Retained::retain(c) }.ok_or_else(|| Error::new(e));
            let _ = tx.send(Sent(r));
        });
        unsafe {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
                false, true, &block,
            )
        };
        rx.recv_timeout(TIMEOUT).map_err(timed_out)?.0.map(Content)
    }

    fn display(&self, id: u32) -> Option<Retained<SCDisplay>> {
        unsafe { self.0.displays() }.iter().find(|d| unsafe { d.displayID() } == id)
    }

    fn window(&self, id: u32) -> Option<Retained<SCWindow>> {
        unsafe { self.0.windows() }.iter().find(|w| unsafe { w.windowID() } == id)
    }

    fn display_filter(&self, id: u32) -> Result<Retained<SCContentFilter>, Error> {
        let display = self.display(id).ok_or_else(|| Error::Failed("that display is gone".into()))?;
        let none = NSArray::new();
        Ok(unsafe { SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), &display, &none) })
    }

    /// The same without anything of ours, now or later, except the window `keep`.
    pub(super) fn display_filter_without_us(&self, id: u32, keep: u32) -> Result<Retained<SCContentFilter>, Error> {
        let display = self.display(id).ok_or_else(|| Error::Failed("that display is gone".into()))?;
        let us = std::process::id() as i32;
        let apps = unsafe { self.0.applications() };
        let kept: Vec<_> = self.window(keep).into_iter().collect();
        let ours: Vec<_> = apps.iter().filter(|a| unsafe { a.processID() } == us).collect();
        Ok(unsafe {
            SCContentFilter::initWithDisplay_excludingApplications_exceptingWindows(
                SCContentFilter::alloc(),
                &display,
                &NSArray::from_retained_slice(&ours),
                &NSArray::from_retained_slice(&kept),
            )
        })
    }
}

fn grab(filter: &SCContentFilter, config: &SCStreamConfiguration) -> Result<CFRetained<CGImage>, Error> {
    let (tx, rx) = sync_channel(1);
    let block = RcBlock::new(move |i: *mut CGImage, e: *mut NSError| {
        let r = std::ptr::NonNull::new(i).map(|i| unsafe { CFRetained::retain(i) }).ok_or_else(|| Error::new(e));
        let _ = tx.send(Sent(r));
    });
    unsafe {
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(filter, config, Some(&block))
    };
    rx.recv_timeout(TIMEOUT).map_err(timed_out)?.0
}

fn config(size: (f64, f64)) -> Retained<SCStreamConfiguration> {
    let c = unsafe { SCStreamConfiguration::new() };
    unsafe {
        c.setWidth(size.0.round() as usize);
        c.setHeight(size.1.round() as usize);
        c.setShowsCursor(false);
        c.setCaptureResolution(SCCaptureResolutionType::Best);
    }
    c
}

/// One display at the moment of capture.
pub struct Frame {
    pub screen: Screen,
    pub image: CFRetained<CGImage>,
}

impl Frame {
    /// The pixels under `area`, given in global points.
    pub fn crop(&self, area: &Rect) -> Option<Bitmap> {
        let s = &self.screen;
        let local = area.translate(-s.frame.x, -s.frame.y).scaled(s.scale).rounded();
        let part = image::crop(&self.image, cg_rect(&local))?;
        Some(image::to_bitmap(&part, s.scale))
    }

    pub fn bitmap(&self) -> Bitmap {
        image::to_bitmap(&self.image, self.screen.scale)
    }
}

/// Every display, frozen at one moment, with what is needed to pick from it.
pub struct Frozen {
    pub frames: Vec<Frame>,
    /// Front to back.
    pub windows: Vec<Window>,
    pub content: Content,
}
unsafe impl Send for Frozen {}

/// Captures all displays at once.
pub fn freeze(screens: &[Screen]) -> Result<Frozen, Error> {
    // The window list and the pixels should describe the same moment.
    let windows = windows();
    let content = Content::load()?;
    let shots: Vec<Result<Sent<Frame>, Error>> = std::thread::scope(|s| {
        let jobs: Vec<_> = screens
            .iter()
            .map(|screen| {
                let content = &content;
                s.spawn(move || {
                    let filter = content.display_filter(screen.id)?;
                    let size = (screen.frame.w * screen.scale, screen.frame.h * screen.scale);
                    grab(&filter, &config(size)).map(|image| Sent(Frame { screen: *screen, image }))
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap()).collect()
    });
    let frames = shots.into_iter().map(|r| r.map(|s| s.0)).collect::<Result<_, _>>()?;
    Ok(Frozen { frames, windows, content })
}

/// One window by itself, whatever covers it. The corners are transparent.
pub fn window(content: &Content, id: u32) -> Result<Bitmap, Error> {
    let w = content.window(id).ok_or_else(|| Error::Failed("that window is gone".into()))?;
    let filter = unsafe { SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &w) };
    let (area, scale) = unsafe { (from_cg(filter.contentRect()), filter.pointPixelScale() as f64) };
    let c = config((area.w * scale, area.h * scale));
    unsafe { c.setIgnoreShadowsSingleWindow(true) };
    grab(&filter, &c).map(|i| image::to_bitmap(&i, scale))
}

// ---- Windows -------------------------------------------------------------

/// Windows a click can take, front to back.
fn windows() -> Vec<Window> {
    let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let Some(list) = CGWindowListCopyWindowInfo(options, 0) else { return vec![] };
    // Safety: the call is documented to return an array of string-keyed dictionaries.
    let list: CFRetained<objc2_core_foundation::CFArray<CFDictionary<CFString, CFType>>> =
        unsafe { CFRetained::cast_unchecked(list) };
    list.iter()
        .filter_map(|d| {
            let number = |k: &CFString| d.get(k).and_then(|v| v.downcast::<CFNumber>().ok()).and_then(|n| n.as_f64());
            let (id, layer, alpha) = unsafe {
                (number(kCGWindowNumber)? as u32, number(kCGWindowLayer)? as i32, number(kCGWindowAlpha).unwrap_or(1.0))
            };
            let bounds = d.get(unsafe { kCGWindowBounds })?.downcast::<CFDictionary>().ok()?;
            let mut frame = CGRect::ZERO;
            if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut frame) } {
                return None;
            }
            let frame = from_cg(frame);
            // Normal, floating, panel, modal and pop-up menu windows. The Dock, the
            // menu bar and system overlays sit on other layers.
            let pickable = matches!(layer, 0 | 3 | 8 | 19 | 101);
            (pickable && alpha > 0.05 && frame.w >= 32.0 && frame.h >= 32.0).then_some(Window { id, frame })
        })
        .collect()
}
