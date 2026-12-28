//! What says that jshot is recording: a clock in the menu bar, and a pill at the
//! top of the screen that is not in the video. The pill stays until the end or, if
//! the user prefers, goes after two seconds and comes back for a pause.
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
    hint: Retained<NSTextField>,
    mic: Retained<NSImageView>,
    voice: Retained<NSTextField>,
    /// Moves the bars, and the layer they are in.
    meter: Option<(Timer, Retained<CALayer>)>,
    listens: bool,
    /// Says that no sound comes.
    silent: bool,
    /// Why the microphone is off, if the user did not turn it off.
    trouble: Option<Microphone>,
    /// When it goes, if the user wants it to: seconds into the video.
    until: f64,
    fading: Option<Timer>,
    hidden: bool,
}

thread_local! {
    static PILL: RefCell<Option<Pill>> = const { RefCell::new(None) };
    static CLOCK: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

fn hint(action: &str) -> String {
    format!("{} to {action}  ·  twice to stop", app::settings().hotkey)
}

/// Where the pill goes on a screen.
fn place(mtm: MainThreadMarker, screen: &sys::Screen, w: f64) -> NSRect {
    let visible = sys::ns_screen(screen.id, mtm).map_or(screen.frame, |s| sys::from_ns(s.visibleFrame(), mtm));
    let area = jshot_core::geometry::rect(visible.x + (visible.w - w) / 2.0, visible.y + 12.0, w, 46.0);
    sys::to_ns(&area.rounded(), mtm)
}

/// The video shows another screen now. The pill goes along.
pub fn moved(mtm: MainThreadMarker, screen: &sys::Screen) {
    PILL.with_borrow(|p| {
        if let Some(p) = p {
            p.panel.setFrame_display(place(mtm, screen, p.panel.frame().size.width), true);
        }
    });
}

/// Returns the number of the window to leave out of the video.
pub fn starting(mtm: MainThreadMarker, screen: &sys::Screen) -> u32 {
    clear(mtm);
    // “Paused” leaves room for the longer “continue”. Keep “twice to stop” in place.
    let pause = hint("pause");
    let width = popup::text_width(mtm, &hint("continue"));
    let divider = 91.0 + width + 10.0;
    let w = divider + 100.0;
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        NSPanel::alloc(mtm),
        place(mtm, screen, w),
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
    dot.setAccessibilityElement(false);
    let status = label(&content, "Starting…", frame(38.0, 11.5, 70.0, 20.0));
    let detail = label(&content, &pause, frame(91.0, 11.5, width, 20.0));
    detail.setAlignment(NSTextAlignment::Right);
    detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let line = NSBox::initWithFrame(NSBox::alloc(mtm), frame(divider, 14.0, 1.0, 18.0));
    line.setBoxType(NSBoxType::Separator);
    content.addSubview(&line);
    let mic = icon("mic.fill", "Microphone", divider + 10.0);
    let voice = label(&content, "Waiting", frame(divider + 30.0, 11.0, 62.0, 20.0));
    voice.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    voice.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let pill = Pill {
        panel,
        dot,
        status,
        hint: detail,
        mic,
        voice,
        meter: None,
        listens: false,
        silent: false,
        trouble: None,
        until: 2.0,
        fading: None,
        hidden: false,
    };
    if !app::settings().voice {
        pill.muted(None);
    }
    pill.panel.orderFrontRegardless();
    CATransaction::flush();
    let window = pill.panel.windowNumber() as u32;
    PILL.set(Some(pill));
    window
}

impl Pill {
    /// Red and running.
    fn recording(&mut self) {
        self.dot.setImage(Some(&symbol("record.circle.fill", "Recording")));
        self.dot.setContentTintColor(Some(&NSColor::systemRedColor()));
        self.status.setStringValue(ns_string!("Recording"));
        self.hint.setStringValue(&NSString::from_str(&hint("pause")));
        if self.listens && !self.silent {
            self.listening();
        } else {
            self.muted(self.trouble);
        }
    }

    fn paused(&mut self) {
        self.show();
        self.still();
        self.dot.setImage(Some(&symbol("pause.circle.fill", "Paused")));
        self.dot.setContentTintColor(Some(&NSColor::systemOrangeColor()));
        self.status.setStringValue(ns_string!("Paused"));
        self.hint.setStringValue(&NSString::from_str(&hint("continue")));
        self.muted(None);
    }

    /// Takes the bars of the microphone away.
    fn still(&mut self) {
        if let Some((_, bars)) = self.meter.take() {
            bars.removeFromSuperlayer();
        }
    }

    fn show(&mut self) {
        self.fading = None;
        self.panel.setAlphaValue(1.0);
        if std::mem::take(&mut self.hidden) {
            self.panel.orderFrontRegardless();
        }
    }

    /// Out of sight, but not gone: a new window would be in the video.
    fn hide(&mut self) {
        self.fading = None;
        self.hidden = true;
        self.still();
        self.panel.orderOut(None);
    }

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
        if self.hidden || !self.listens || elapsed < 2.0 || self.silent != record::sound() {
            return;
        }
        self.silent = !self.silent;
        self.trouble = self.silent.then_some(Microphone::Silent);
        if self.silent {
            self.still();
            self.muted(self.trouble);
            // A warning needs more time to be seen.
            self.until += 4.0;
        } else {
            self.listening();
        }
    }

    fn muted(&self, microphone: Option<Microphone>) {
        let (text, description) = match microphone {
            Some(Microphone::Blocked) => ("Blocked", "Microphone access blocked"),
            Some(Microphone::Missing) => ("No mic", "No microphone connected"),
            Some(Microphone::Silent) => ("No sound", "No sound from microphone"),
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
        p.listens = microphone == Some(Microphone::Ready);
        p.trouble = microphone.filter(|_| !p.listens);
        p.recording();
    });
    tick();
}

/// A pause began or is over. `voice` tells whether the microphone works, once that is known.
pub fn switched(_mtm: MainThreadMarker, voice: Option<bool>) {
    PILL.with_borrow_mut(|p| {
        let Some(p) = p else { return };
        if record::is_paused() {
            return p.paused();
        }
        if p.listens && voice == Some(false) {
            (p.listens, p.trouble) = (false, Some(Microphone::Missing));
        }
        p.still();
        p.recording();
        p.until = record::elapsed().unwrap_or(0.0) + 2.0;
    });
    tick();
}

/// The last few microphone samples. At silence the bars settle into dots.
fn meter(slot: &NSTextField) -> (Timer, Retained<CALayer>) {
    slot.setWantsLayer(true);
    let all = CALayer::new();
    slot.layer().unwrap().addSublayer(&all);
    let color = NSColor::labelColor().CGColor();
    let center = 8.0; // The middle of the pill, from the top of the label.
    let bars: [_; 8] = std::array::from_fn(|i| {
        let bar = CALayer::new();
        bar.setCornerRadius(1.5);
        bar.setBackgroundColor(Some(&color));
        bar.setFrame(frame(4.0 + i as f64 * 6.0, center - 1.5, 3.0, 3.0));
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
            bar.setFrame(frame(bar.frame().origin.x, center - h * 0.5, 3.0, h));
        }
        CATransaction::commit();
    });
    (timer, all)
}

fn tick() {
    menu::refresh();
    let Some(s) = record::elapsed().filter(|_| !record::is_paused()) else {
        return CLOCK.set(None);
    };
    // After a pause the bar may need to fade between ticks of the clock.
    let mut next = 1.0 - s.fract();
    PILL.with_borrow_mut(|p| {
        let Some(p) = p.as_mut().filter(|p| !p.hidden) else { return };
        p.check(s);
        if app::settings().fade_bar && p.fading.is_none() {
            if s >= p.until {
                fade(p);
            } else {
                next = next.min(p.until - s);
            }
        }
    });
    CLOCK.set(Some(Timer::new(next, false, |_| tick())));
}

fn reduced_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

fn fade(p: &mut Pill) {
    if reduced_motion() {
        return p.hide();
    }
    p.panel.animator().setAlphaValue(0.0);
    p.fading = Some(Timer::new(0.3, false, |_| PILL.with_borrow_mut(|p| p.iter_mut().for_each(Pill::hide))));
}

pub fn stopping(mtm: MainThreadMarker) {
    clear(mtm);
}

pub fn clear(_mtm: MainThreadMarker) {
    CLOCK.set(None);
    if let Some(p) = PILL.take() {
        p.panel.orderOut(None);
    }
    menu::refresh();
}
