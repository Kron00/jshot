//! The start pill lasts two seconds, or longer if the microphone gives no sound.
//! Only the menu bar clock stays until stop.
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
    timeout: Option<Timer>,
}

thread_local! {
    static PILL: RefCell<Option<Pill>> = const { RefCell::new(None) };
    static CLOCK: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

/// The engine needs the panel on screen before capture starts to exclude it.
pub fn starting(mtm: MainThreadMarker, screen: &sys::Screen) {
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
    let pill = Pill { panel, dot, status, mic, voice, meter: None, listens: false, timeout: None };
    if !settings.voice {
        pill.muted(None);
    }
    pill.panel.orderFrontRegardless();
    CATransaction::flush();
    PILL.set(Some(pill));
}

impl Pill {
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
            p.mic.setAccessibilityLabel(Some(ns_string!("Microphone on")));
            p.mic.setContentTintColor(Some(&NSColor::labelColor()));
            if reduced_motion() {
                p.voice.setTextColor(Some(&NSColor::labelColor()));
                p.voice.setStringValue(ns_string!("Mic on"));
            } else {
                p.voice.setStringValue(ns_string!(""));
                p.meter = Some(meter(&p.voice));
            }
        } else {
            p.muted(microphone);
        }
        p.timeout = Some(Timer::new(2.0, false, settle));
    });
    tick();
}

/// By now a working microphone has given some sound. If not, better to say so
/// than to let somebody talk to a dead one.
fn settle(mtm: MainThreadMarker) {
    let silent = PILL.with_borrow_mut(|p| {
        let Some(p) = p.as_mut().filter(|p| p.listens && !record::sound()) else { return false };
        if let Some((_, bars)) = p.meter.take() {
            bars.removeFromSuperlayer();
        }
        p.muted(Some(Microphone::Silent));
        p.timeout = Some(Timer::new(4.0, false, fade));
        true
    });
    if !silent {
        fade(mtm);
    }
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
    // Schedule on each whole second, so a slow tick doesn't cause drift.
    CLOCK.set(record::elapsed().map(|s| Timer::new(1.0 - s.fract(), false, |_| tick())));
}

fn reduced_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

fn fade(_: MainThreadMarker) {
    if reduced_motion() {
        hide();
        return;
    }
    PILL.with_borrow_mut(|p| {
        if let Some(p) = p {
            p.meter = None;
            p.panel.animator().setAlphaValue(0.0);
            p.timeout = Some(Timer::new(0.3, false, |_| hide()));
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
