//! One independent responder and document per editor window.
mod controls;
mod paint;

use super::{frame, front, popup, sys, window};
use crate::mac::app;
use controls::{COLORS, Controls, TOOLS, WIDTHS};
use jshot_core::document::{ItemId, Shape, Style};
use jshot_core::geometry::pt;
use jshot_core::layout::Viewport;
use jshot_core::markup::{Markup, Tool};
use jshot_core::{Bitmap, Point, Rect};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::*;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;
use sys::{image, render};

struct State {
    model: RefCell<Markup>,
    image: CFRetained<CGImage>,
    viewport: Cell<Viewport>,
    controls: OnceCell<Controls>,
    text: RefCell<Option<(ItemId, Retained<NSTextView>)>>,
    copying: Cell<bool>,
}

thread_local! {
    static WINDOWS: RefCell<Vec<Retained<NSWindow>>> = const { RefCell::new(Vec::new()) };
}

pub fn visible() -> bool {
    WINDOWS.with_borrow(|w| !w.is_empty())
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "JshotCanvas"]
    #[ivars = State]
    struct Canvas;
    unsafe impl NSObjectProtocol for Canvas {}
    unsafe impl NSWindowDelegate for Canvas {
        #[unsafe(method(windowWillClose:))]
        fn close(&self, _: &NSNotification) {
            if let Some(w) = self.window() {
                w.setDelegate(None);
                WINDOWS.with_borrow_mut(|windows| windows.retain(|other| *other != w));
                sys::on_main(move |mtm| {
                    // AppKit can keep a closed window around. Detach the pixels now.
                    w.setContentView(None);
                    if !visible() {
                        NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
                    }
                    sys::trim_memory();
                    super::trim_when_idle();
                });
            }
        }
        #[unsafe(method(windowDidResize:))]
        fn resized(&self, _: &NSNotification) { self.fit(); }
    }

    impl Canvas {
        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool { true }
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts(&self) -> bool { true }
        #[unsafe(method(drawRect:))]
        fn draw(&self, dirty: NSRect) { paint::draw(self.ivars(), dirty); }
        #[unsafe(method(resetCursorRects))]
        fn cursors(&self) {
            let cursor = match self.ivars().model.borrow().tool {
                Tool::Select => NSCursor::arrowCursor(),
                Tool::Text => NSCursor::IBeamCursor(),
                _ => NSCursor::crosshairCursor(),
            };
            self.addCursorRect_cursor(self.bounds(), &cursor);
        }
        #[unsafe(method(mouseDown:))]
        fn down(&self, e: &NSEvent) {
            self.finish_text();
            self.window().unwrap().makeFirstResponder(Some(self));
            let v = self.ivars().viewport.get();
            let p = v.pixel(self.point(e));
            let text = self.ivars().model.borrow_mut().press(p, 7.0 / v.scale, e.clickCount() > 1);
            if let Some(id) = text { self.start_text(id); }
            self.refresh();
        }
        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, e: &NSEvent) {
            let p = self.ivars().viewport.get().pixel(self.point(e));
            self.ivars().model.borrow_mut().drag(p, e.modifierFlags().contains(NSEventModifierFlags::Shift));
            self.setNeedsDisplay(true);
        }
        #[unsafe(method(mouseUp:))]
        fn up(&self, _: &NSEvent) {
            let crop = self.crop();
            self.ivars().model.borrow_mut().finish();
            if crop != self.crop() { self.fit(); } else { self.refresh(); }
        }
        #[unsafe(method(scrollWheel:))]
        fn scroll(&self, e: &NSEvent) {
            self.finish_text();
            let k = if e.hasPreciseScrollingDeltas() { 1.0 } else { 12.0 };
            let delta = pt(k * e.scrollingDeltaX(), k * e.scrollingDeltaY());
            let viewport = &self.ivars().viewport;
            viewport.set(viewport.get().pan(delta, self.crop(), self.view()));
            self.setNeedsDisplay(true);
        }
        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, e: &NSEvent) { self.zoom(1.0 + e.magnification(), self.point(e)); }
        #[unsafe(method(performKeyEquivalent:))]
        fn equivalent(&self, e: &NSEvent) -> bool {
            let flags = e.modifierFlags();
            if e.r#type() == NSEventType::KeyDown && flags.contains(NSEventModifierFlags::Command)
                && !flags.intersects(NSEventModifierFlags::Option | NSEventModifierFlags::Control) {
                match e.keyCode() {
                    24 | 69 => { self.zoom(1.25, self.view().center()); true }
                    27 | 78 => { self.zoom(0.8, self.view().center()); true }
                    29 | 82 => { self.fit(); true }
                    8 => { self.export(); true }
                    _ => false,
                }
            } else { false }
        }
        #[unsafe(method(keyDown:))]
        fn key(&self, e: &NSEvent) { self.key_pressed(e); }
        #[unsafe(method(cancelOperation:))]
        fn cancel(&self, _: &AnyObject) { self.escape(); }
        #[unsafe(method(tool:))]
        fn tool(&self, b: &NSSegmentedControl) { self.choose(TOOLS[b.selectedSegment() as usize].0); }
        #[unsafe(method(color:))]
        fn color(&self, b: &NSButton) { self.style(|s| s.color = COLORS[b.tag() as usize].0); }
        #[unsafe(method(width:))]
        fn width(&self, b: &NSSegmentedControl) { self.style(|s| s.width = WIDTHS[b.selectedSegment() as usize]); }
        #[unsafe(method(history:))]
        fn history(&self, b: &NSSegmentedControl) { self.restore(b.selectedSegment() == 1); }
        #[unsafe(method(undo:))]
        fn undo(&self, _: &AnyObject) { self.restore(false); }
        #[unsafe(method(redo:))]
        fn redo(&self, _: &AnyObject) { self.restore(true); }
        #[unsafe(method(delete:))]
        fn delete(&self, _: &AnyObject) { self.delete_selection(); }
        #[unsafe(method(copy:))]
        fn copy(&self, _: &AnyObject) { self.export(); }
        #[unsafe(method(fit:))]
        fn fit_button(&self, _: &AnyObject) { self.fit(); }
    }
);

impl Canvas {
    fn view(&self) -> Rect {
        sys::from_cg(self.bounds())
    }
    fn crop(&self) -> Rect {
        self.ivars().model.borrow().doc.crop()
    }
    fn point(&self, e: &NSEvent) -> Point {
        let p = self.convertPoint_fromView(e.locationInWindow(), None);
        pt(p.x, p.y)
    }
    fn refresh(&self) {
        let s = self.ivars();
        if let Some(bar) = s.controls.get() {
            bar.update(&s.model.borrow(), s.viewport.get().scale);
        }
        if let Some(w) = self.window() {
            w.invalidateCursorRectsForView(self);
        }
        self.setNeedsDisplay(true);
    }
    fn fit(&self) {
        self.finish_text();
        let scale = self.ivars().model.borrow().doc.scale();
        self.ivars().viewport.set(Viewport::fit(self.crop(), self.view(), 1.0 / scale));
        self.refresh();
    }
    fn zoom(&self, factor: f64, anchor: Point) {
        self.finish_text();
        let viewport = &self.ivars().viewport;
        viewport.set(viewport.get().zoom(factor, anchor, self.crop(), self.view()));
        self.refresh();
    }
    fn choose(&self, tool: Tool) {
        self.finish_text();
        self.ivars().model.borrow_mut().choose(tool);
        self.refresh();
    }
    fn style(&self, change: impl FnOnce(&mut Style)) {
        self.finish_text();
        let mut m = self.ivars().model.borrow_mut();
        if let Some(mut style) = m.style() {
            change(&mut style);
            m.restyle(style, render::measure_text);
        }
        drop(m);
        self.refresh();
    }
    fn restore(&self, redo: bool) {
        self.finish_text();
        let crop = self.crop();
        {
            let mut m = self.ivars().model.borrow_mut();
            m.finish();
            m.selected = None;
            if redo {
                m.doc.redo();
            } else {
                m.doc.undo();
            }
        }
        if crop != self.crop() {
            self.fit();
        } else {
            self.refresh();
        }
    }
    fn delete_selection(&self) {
        self.ivars().model.borrow_mut().delete();
        self.refresh();
    }
    fn escape(&self) {
        if self.ivars().text.borrow().is_some() {
            self.finish_text();
        } else if self.ivars().model.borrow_mut().selected.take().is_none() {
            self.window().unwrap().close();
            return;
        }
        self.refresh();
    }
    fn key_pressed(&self, e: &NSEvent) {
        if e.modifierFlags()
            .intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control | NSEventModifierFlags::Option)
        {
            return;
        }
        let step = if e.modifierFlags().contains(NSEventModifierFlags::Shift) { 10.0 } else { 1.0 };
        match e.keyCode() {
            53 => self.escape(),
            51 | 117 => self.delete_selection(),
            123..=126 => {
                let delta = [pt(-step, 0.0), pt(step, 0.0), pt(0.0, step), pt(0.0, -step)];
                self.ivars().model.borrow_mut().nudge(delta[(e.keyCode() - 123) as usize]);
                self.refresh();
            }
            _ => {
                if let Some(key) = e.charactersIgnoringModifiers()
                    && let Some(t) = TOOLS.iter().find(|t| key.to_string().eq_ignore_ascii_case(t.3))
                {
                    self.choose(t.0);
                }
            }
        }
    }

    fn start_text(&self, id: ItemId) {
        let s = self.ivars();
        let v = s.viewport.get();
        let mut m = s.model.borrow_mut();
        let item = m.doc.item(id).unwrap();
        let Shape::Text { at, text, .. } = &item.shape else { return };
        let x = v.origin.x + at.x * v.scale;
        let y = v.origin.y + at.y * v.scale;
        let size = m.doc.font_size(&item.style) * v.scale;
        let color = render::ns_color(item.style.color);
        let measured = render::measure_text(text, size);
        let editor = NSTextView::initWithFrame(
            NSTextView::alloc(self.mtm()),
            frame(x, y, measured.w.max(48.0) + 6.0, measured.h.max(size * 1.5)),
        );
        editor.setAccessibilityLabel(Some(ns_string!("Annotation text")));
        editor.setRichText(false);
        editor.setDrawsBackground(false);
        editor.setAllowsUndo(true);
        editor.setTextContainerInset(NSSize::ZERO);
        editor.setHorizontallyResizable(true);
        editor.setVerticallyResizable(true);
        editor.setMaxSize(NSSize { width: 100000.0, height: 100000.0 });
        if let Some(container) = unsafe { editor.textContainer() } {
            container.setLineFragmentPadding(0.0);
            container.setWidthTracksTextView(false);
            container.setContainerSize(NSSize { width: 100000.0, height: 100000.0 });
        }
        editor.setString(&NSString::from_str(text));
        editor.setFont(Some(&render::font(size)));
        editor.setTextColor(Some(&color));
        editor.setInsertionPointColor(Some(&color));
        // Only the native field draws this run while it has the insertion point.
        m.doc.update(id, |i| {
            if let Shape::Text { text, .. } = &mut i.shape {
                text.clear();
            }
        });
        drop(m);
        self.addSubview(&editor);
        self.window().unwrap().makeFirstResponder(Some(&editor));
        editor.setSelectedRange(NSRange::new(editor.string().length(), 0));
        s.text.replace(Some((id, editor)));
    }

    fn finish_text(&self) {
        let Some((id, editor)) = self.ivars().text.take() else { return };
        self.window().unwrap().makeFirstResponder(Some(self));
        let text = editor.string().to_string();
        editor.removeFromSuperview();
        let mut m = self.ivars().model.borrow_mut();
        let size = m.doc.font_size(&m.doc.item(id).unwrap().style);
        let bounds = render::measure_text(&text, size);
        m.set_text(id, text, bounds);
    }

    fn export(&self) {
        if self.ivars().copying.replace(true) {
            return;
        }
        self.finish_text();
        let snip = render::export(&self.ivars().model.borrow().doc);
        let w = self.window().unwrap();
        app::copy(snip, move || {
            if w.isVisible() || w.isMiniaturized() {
                w.close();
            }
        });
    }
}

pub fn open(mtm: MainThreadMarker, snip: Arc<Bitmap>) {
    let screen = popup::screen(mtm).or_else(|| NSScreen::mainScreen(mtm)).unwrap();
    let available = screen.visibleFrame();
    let size = NSSize {
        width: (snip.width() as f64 / snip.scale + 32.0).max(590.0).min(available.size.width - 48.0),
        height: (snip.height() as f64 / snip.scale + 124.0).max(332.0).min(available.size.height - 84.0),
    };
    if !visible() {
        NSApplication::sharedApplication(mtm).setActivationPolicy(NSApplicationActivationPolicy::Regular);
    }
    let w = window(mtm, "jshot", size, NSWindowStyleMask::Resizable | NSWindowStyleMask::Miniaturizable);
    w.setContentMinSize(NSSize { width: 590.0, height: 270.0 });
    let root = w.contentView().unwrap();
    let area = frame(0.0, 44.0, size.width, size.height - 92.0);
    let state = State {
        image: image::to_cg(&snip),
        viewport: Cell::new(Viewport::fit(snip.bounds(), sys::from_cg(area), 1.0 / snip.scale)),
        model: RefCell::new(Markup::new(snip)),
        text: RefCell::new(None),
        controls: OnceCell::new(),
        copying: Cell::new(false),
    };
    let canvas: Retained<Canvas> =
        unsafe { msg_send![super(Canvas::alloc(mtm).set_ivars(state)), initWithFrame: area] };
    canvas.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    canvas.setAccessibilityLabel(Some(ns_string!("Screenshot canvas")));
    canvas.setClipsToBounds(true);
    root.addSubview(&canvas);
    canvas.ivars().controls.get_or_init(|| Controls::new(&root, &canvas));
    w.setDelegate(Some(ProtocolObject::from_ref(&*canvas)));
    w.makeFirstResponder(Some(&canvas));
    w.setFrameOrigin(NSPoint {
        x: (available.origin.x + (available.size.width - w.frame().size.width) / 2.0).round(),
        y: (available.origin.y + (available.size.height - w.frame().size.height) / 2.0).round(),
    });
    WINDOWS.with_borrow_mut(|windows| windows.push(w.clone()));
    canvas.fit();
    front(&w);
}
