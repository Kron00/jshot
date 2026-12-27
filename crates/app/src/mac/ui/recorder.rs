//! What says that jshot is recording: a clock in the menu bar, and a pill at the
//! top of the screen that is not in the video. The pill stays until the end or, if
//! the user prefers, goes after two seconds.
use super::popup::{self, Timer};
use super::{floating, frame, label, menu, symbol, sys};
use crate::mac::{app, record};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::{CALayer, CATransaction};
use std::cell::RefCell;
use sys::permissions::Microphone;

struct Pill {
    panel: Retained<NSPanel>,
    dot: Retained<NSImageView>,
    status: Retained<NSTextField>,
    mic: Retained<NSImageView>,
    voice: Retained<NSTextField>,
    /// Moves the bars, and the layer they are in.
    meter: Option<(Timer, Retained<CALayer>)>,
    listens: bool,
    /// Says that no sound comes.
    silent: bool,
    fading: Option<Timer>,
}

thread_local! {
    static PILL: RefCell<Option<Pill>> = const { RefCell::new(None) };
    static CLOCK: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

/// Returns the number of the window to leave out of the video.
pub fn starting(mtm: MainThreadMarker, screen: &sys::Screen) -> u32 {
    clear(mtm);
    let visible = sys::ns_screen(screen.id, mtm).map_or(screen.frame, |s| sys::from_ns(s.visibleFrame(), mtm));
    let settings = app::settings();
    let stop = format!("{} to stop", settings.hotkey);
    let width = popup::text_width(mtm, &stop);
    let divider = 107.0 + width + 10.0;
    let w = divider + 94.0;
    let area = jshot_core::geometry::rect(visible.x + (visible.w - w) / 2.0, visible.y + 12.0, w, 46.0).rounded();
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        sys::to_ns(&area, mtm),
        NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    floating(&panel);
    panel.setIgnoresMouseEvents(true);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    let content = popup::surface(&panel);
    let icon = |name, description, x| {
        let view = NSImageView::imageViewWithImage(&symbol(name, description), mtm);
        view.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        view.setFrame(frame(x, 13.0, 19.0, 20.0));
        content.addSubview(&view);
        view
    };
    let dot = icon("record.circle", "Starting recording", 14.0);
    let status = label(&content, "Starting…", frame(38.0, 13.0, 69.0, 20.0));
    let detail = label(&content, &stop, frame(107.0, 13.0, width, 20.0));
    detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let line = NSBox::initWithFrame(NSBox::alloc(mtm), frame(divider, 14.0, 1.0, 18.0));
    line.setBoxType(NSBoxType::Separator);
    content.addSubview(&line);
    let mic = icon("mic.fill", "Microphone", divider + 10.0);
    let voice = label(&content, "Waiting", frame(divider + 30.0, 13.0, 62.0, 20.0));
    voice.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    voice.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let pill = Pill { panel, dot, status, mic, voice, meter: None, listens: false, silent: false, fading: None };
    if !settings.voice {
        pill.muted(None);
    }
    pill.panel.orderFrontRegardless();
    CATransaction::flush();
    let window = pill.panel.windowNumber() as u32;
    PILL.set(Some(pill));
    window
}

impl Pill {
    fn listening(&mut self) {
        self.mic.setImage(Some(&symbol("mic.fill", "Microphone on")));
        self.mic.setAccessibilityLabel(Some(ns_string!("Microphone on")));
        self.mic.setContentTintColor(Some(&NSColor::labelColor()));
        if reduced_motion() {
            self.voice.setTextColor(Some(&NSColor::labelColor()));
            self.voice.setStringValue(ns_string!("Mic on"));
        } else {
            self.voice.setStringValue(ns_string!(""));
            self.meter = Some(meter(&self.voice));
        }
    }

    /// Whoever talks to a dead microphone should know. A working one has given
    /// some sound after two seconds, even in an empty room.
    fn check(&mut self, elapsed: f64) {
        if !self.listens || elapsed < 2.0 || self.silent != record::sound() {
            return;
        }
        self.silent = !self.silent;
        if self.silent {
            if let Some((_, bars)) = self.meter.take() {
                bars.removeFromSuperlayer();
            }
            self.muted(Some(Microphone::Silent));
        } else {
            self.listening();
        }
    }

    fn muted(&self, microphone: Option<Microphone>) {
        let (text, description) = match microphone {
            Some(Microphone::Blocked) => ("Blocked", "Microphone access blocked"),
            Some(Microphone::Missing) => ("No mic", "No microphone connected"),
            Some(Microphone::Silent) => ("No sound", "No sound from the microphone"),
            _ => ("Mic off", "Microphone off"),
        };
        self.mic.setImage(Some(&symbol("mic.slash.fill", description)));
        self.mic.setAccessibilityLabel(Some(&NSString::from_str(description)));
        let color = if microphone.is_some() { NSColor::systemOrangeColor() } else { NSColor::secondaryLabelColor() };
        self.mic.setContentTintColor(Some(&color));
        self.voice.setTextColor(Some(&NSColor::labelColor()));
        self.voice.setStringValue(&NSString::from_str(text));
    }
}

/// The first frame is in. None means the user chose to record without sound.
pub fn started(_mtm: MainThreadMarker, microphone: Option<Microphone>) {
    PILL.with_borrow_mut(|p| {
        let Some(p) = p else { return };
        p.dot.setImage(Some(&symbol("record.circle.fill", "Recording")));
        p.dot.setContentTintColor(Some(&NSColor::systemRedColor()));
        p.status.setStringValue(ns_string!("Recording"));
        p.listens = microphone == Some(Microphone::Ready);
        if p.listens {
            p.listening();
        } else {
            p.muted(microphone);
        }
    });
    tick();
}

/// The last few microphone samples. At silence the bars settle into dots.
fn meter(slot: &NSTextField) -> (Timer, Retained<CALayer>) {
    slot.setWantsLayer(true);
    let all = CALayer::new();
    slot.layer().unwrap().addSublayer(&all);
    let color = NSColor::labelColor().CGColor();
    let bars: [_; 8] = std::array::from_fn(|i| {
        let bar = CALayer::new();
        bar.setCornerRadius(1.5);
        bar.setBackgroundColor(Some(&color));
        bar.setFrame(frame(4.0 + i as f64 * 6.0, 8.5, 3.0, 3.0));
        all.addSublayer(&bar);
        bar
    });
    let bars = dispatch2::MainThreadBound::new(bars, slot.mtm());
    let timer = Timer::new(0.05, true, move |mtm| {
        let bars = bars.get(mtm);
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        for (i, bar) in bars.iter().enumerate() {
            let h = match bars.get(i + 1) {
                Some(next) => next.frame().size.height,
                None => 3.0 + (f64::from(record::level()) * 14.0).round(),
            };
            bar.setFrame(frame(bar.frame().origin.x, 10.0 - h * 0.5, 3.0, h));
        }
        CATransaction::commit();
    });
    (timer, all)
}

fn tick() {
    menu::refresh();
    let elapsed = record::elapsed();
    if let Some(s) = elapsed {
        let silent = PILL.with_borrow_mut(|p| {
            p.as_mut().is_some_and(|p| {
                p.check(s);
                p.silent
            })
        });
        // A warning needs more time to be seen.
        if app::settings().fade_bar && s >= if silent { 6.0 } else { 2.0 } {
            fade();
        }
    }
    // Schedule on each whole second, so a slow tick doesn't cause drift.
    CLOCK.set(elapsed.map(|s| Timer::new(1.0 - s.fract(), false, |_| tick())));
}

fn reduced_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

fn fade() {
    if reduced_motion() {
        return hide();
    }
    PILL.with_borrow_mut(|p| {
        if let Some(p) = p {
            p.panel.animator().setAlphaValue(0.0);
            p.fading = Some(Timer::new(0.3, false, |_| hide()));
        }
    });
}

fn hide() {
    if let Some(p) = PILL.take() {
        p.panel.orderOut(None);
    }
}

pub fn stopping(mtm: MainThreadMarker) {
    clear(mtm);
}

pub fn clear(_mtm: MainThreadMarker) {
    CLOCK.set(None);
    hide();
    menu::refresh();
}
