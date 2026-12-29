//! What says that jshot is recording: a clock in the menu bar, and a pill at the
//! top of the screen that is not in the video. The pill stays until the end or, if
//! the user prefers, goes after two seconds and comes back for a pause.
use super::popup::{self, Timer};
use super::{floating, frame, label, menu, sketch, symbol, sys};
use crate::mac::{app, record};
use jshot_core::sketch::Tool;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use objc2_quartz_core::{CALayer, CATransaction};
use std::cell::RefCell;
use sys::permissions::Microphone;

const TOOLS: [(Tool, &str, &str); 4] = [
    (Tool::Arrow, "arrow.up.right", "Arrow"),
    (Tool::Circle, "circle", "Circle"),
    (Tool::Box, "rectangle", "Box"),
    (Tool::Pen, "pencil.tip", "Pen"),
];

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "JshotBar"]
    struct Panel;
    unsafe impl NSObjectProtocol for Panel {}
    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_key(&self) -> bool { false }
        #[unsafe(method(draw:))]
        fn draw(&self, _: &AnyObject) { draw(self.mtm(), !sketch::active()); }
        #[unsafe(method(tool:))]
        fn tool(&self, tools: &NSSegmentedControl) { sketch::choose(TOOLS[tools.selectedSegment() as usize].0); }
        #[unsafe(method(undo:))]
        fn undo(&self, _: &AnyObject) { sketch::undo(); }
    }
);

/// To draw on the screen. The tools take the place of the hint.
struct Drawing {
    switch: Retained<NSButton>,
    tools: Retained<NSSegmentedControl>,
    undo: Retained<NSButton>,
}

struct Pill {
    panel: Retained<Panel>,
    screen: sys::Screen,
    /// There if the user wants to draw.
    drawing: Option<Drawing>,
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
    // What is drawn belongs to the screen before.
    draw(mtm, false);
    PILL.with_borrow_mut(|p| {
        if let Some(p) = p {
            p.screen = *screen;
            p.panel.setFrame_display(place(mtm, screen, p.panel.frame().size.width), true);
        }
    });
}

/// Lets the user draw on the screen, or takes everything they drew away.
pub fn draw(mtm: MainThreadMarker, on: bool) {
    let Some(screen) = PILL.with_borrow(|p| {
        let p = p.as_ref()?;
        let d = p.drawing.as_ref()?;
        d.switch.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        let tint = if on { NSColor::systemRedColor() } else { NSColor::labelColor() };
        d.switch.setContentTintColor(Some(&tint));
        let does = if on { "Stop drawing and clear" } else { "Draw on screen" };
        d.switch.setAccessibilityLabel(Some(&NSString::from_str(does)));
        d.switch.setToolTip(Some(&NSString::from_str(&if on { format!("{does} (Esc)") } else { does.into() })));
        d.tools.setHidden(!on);
        d.undo.setHidden(!on);
        p.hint.setHidden(on);
        Some(p.screen)
    }) else {
        return;
    };
    if on { sketch::open(mtm, &screen) } else { sketch::close() }
}

/// Returns the number of the window to leave out of the video.
pub fn starting(mtm: MainThreadMarker, screen: &sys::Screen) -> u32 {
    clear(mtm);
    // “Paused” leaves room for the longer “continue”. Keep “twice to stop” in place.
    let pause = hint("pause");
    let mut width = popup::text_width(mtm, &hint("continue"));
    let draws = app::settings().draw;
    // Even a short hint like F5 has to leave room for four tools and Undo.
    let tools_start = 112.0;
    if draws {
        width = width.max(199.0);
    }
    let divider = 91.0 + width + 10.0;
    let w = divider + if draws { 144.0 } else { 100.0 };
    let panel: Retained<Panel> = unsafe {
        msg_send![Panel::alloc(mtm),
        initWithContentRect: place(mtm, screen, w), styleMask: NSWindowStyleMask::NonactivatingPanel,
        backing: NSBackingStoreType::Buffered, defer: false]
    };
    floating(&panel);
    panel.setIgnoresMouseEvents(!draws);
    // It can be in the way now that clicks do not go through it.
    panel.setMovableByWindowBackground(draws);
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
    let line = |x| {
        let line = NSBox::initWithFrame(NSBox::alloc(mtm), frame(x, 14.0, 1.0, 18.0));
        line.setBoxType(NSBoxType::Separator);
        content.addSubview(&line);
    };
    line(divider);
    let mic = icon("mic.fill", "Microphone", divider + 10.0);
    let voice = label(&content, "Waiting", frame(divider + 30.0, 11.0, 62.0, 20.0));
    voice.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    voice.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let drawing = draws.then(|| {
        line(w - 44.0);
        let button = |name, title, rect, action| {
            let b = unsafe {
                NSButton::buttonWithImage_target_action(&symbol(name, title), Some(&panel), Some(action), mtm)
            };
            b.setBordered(false);
            b.setFrame(rect);
            b.setToolTip(Some(&NSString::from_str(title)));
            content.addSubview(&b);
            b
        };
        let switch = button("pencil.tip.crop.circle", "Draw on screen", frame(w - 44.0, 2.0, 42.0, 42.0), sel!(draw:));
        switch.setButtonType(NSButtonType::Toggle);
        switch.setAlternateImage(Some(&symbol("pencil.tip.crop.circle.fill", "Draw on screen")));
        switch.setSymbolConfiguration(Some(&NSImageSymbolConfiguration::configurationWithPointSize_weight(
            22.0,
            unsafe { NSFontWeightMedium },
        )));
        switch.setContentTintColor(Some(&NSColor::labelColor()));
        let undo = button("arrow.uturn.backward", "Undo", frame(divider - 40.0, 7.0, 32.0, 32.0), sel!(undo:));
        undo.setToolTip(Some(ns_string!("Undo (⌘Z)")));
        undo.setHidden(true);
        let tools = NSSegmentedControl::initWithFrame(
            NSSegmentedControl::alloc(mtm),
            frame(tools_start, 7.0, divider - tools_start - 44.0, 32.0),
        );
        tools.setControlSize(NSControlSize::Large);
        tools.setSegmentCount(TOOLS.len() as isize);
        for (i, (tool, name, title)) in TOOLS.iter().enumerate() {
            tools.setImage_forSegment(Some(&symbol(name, title)), i as isize);
            tools.setToolTip_forSegment(Some(&NSString::from_str(title)), i as isize);
            tools.setSelected_forSegment(*tool == sketch::tool(), i as isize);
        }
        unsafe {
            tools.setTarget(Some(&panel));
            tools.setAction(Some(sel!(tool:)));
        }
        tools.setHidden(true);
        content.addSubview(&tools);
        Drawing { switch, tools, undo }
    });
    let pill = Pill {
        panel,
        screen: *screen,
        drawing,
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
        // The way to draw is in the bar.
        if app::settings().fade_bar && p.drawing.is_none() && p.fading.is_none() {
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
    sketch::close();
    if let Some(p) = PILL.take() {
        p.panel.orderOut(None);
    }
    menu::refresh();
}
