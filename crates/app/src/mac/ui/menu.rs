//! The menu bar item, which can be hidden and counts during a recording, and the menus behind the shortcuts.
use super::{settings, symbol, sys};
use crate::mac::{app, record};
use jshot_core::recording::clock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::{OnceCell, RefCell};

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "JshotCommands"]
    struct Commands;
    unsafe impl NSObjectProtocol for Commands {}
    impl Commands {
        #[unsafe(method(snip:))]
        fn snip(&self, _: &AnyObject) {
            // Let menu tracking finish before freezing the displays.
            sys::on_main(app::snip);
        }

        #[unsafe(method(record:))]
        fn record(&self, _: &AnyObject) {
            sys::on_main(record::start);
        }

        #[unsafe(method(stop:))]
        fn stop(&self, _: &AnyObject) { record::stop(self.mtm()); }

        #[unsafe(method(settings:))]
        fn settings(&self, _: &AnyObject) { settings::show(self.mtm()); }
    }
);

struct Menu {
    /// In the menu bar while this is there.
    icon: RefCell<Option<Retained<NSStatusItem>>>,
    menu: Retained<NSMenu>,
    commands: Retained<Commands>,
    snip: Retained<NSMenuItem>,
    record: Option<Retained<NSMenuItem>>,
}

thread_local! {
    static MENU: OnceCell<Menu> = const { OnceCell::new() };
}

fn icon(menu: &NSMenu) -> Retained<NSStatusItem> {
    let icon = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    icon.setMenu(Some(menu));
    icon
}

/// The usual icon with its menu or, during a recording, its length. Then a click
/// stops it.
fn dress(icon: &NSStatusItem, menu: &Menu, recording: Option<f64>) {
    let Some(button) = icon.button(menu.menu.mtm()) else { return };
    let Some(seconds) = recording else {
        icon.setMenu(Some(&menu.menu));
        button.setImagePosition(NSCellImagePosition::ImageOnly);
        button.setImage(Some(&symbol("viewfinder", "jshot")));
        button.setTitle(ns_string!(""));
        button.setAccessibilityLabel(Some(ns_string!("jshot")));
        return;
    };
    if icon.menu(menu.menu.mtm()).is_some() {
        icon.setMenu(None);
        let red = NSImageSymbolConfiguration::configurationWithHierarchicalColor(&NSColor::systemRedColor());
        let stop = symbol("stop.circle.fill", "Stop recording");
        let stop = stop.imageWithSymbolConfiguration(&red).unwrap_or(stop);
        stop.setTemplate(false);
        button.setImage(Some(&stop));
        button.setImagePosition(NSCellImagePosition::ImageLeading);
        button.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(0.0, unsafe { NSFontWeightRegular })));
        unsafe {
            button.setTarget(Some(&menu.commands));
            button.setAction(Some(sel!(stop:)));
        }
    }
    let time = clock(seconds);
    button.setTitle(&NSString::from_str(&time));
    button.setAccessibilityLabel(Some(&NSString::from_str(&format!("Stop recording, {time} elapsed"))));
}

/// Brings the menu bar in line with the settings.
pub fn refresh() {
    MENU.with(|menu| {
        let Some(menu) = menu.get() else { return };
        let mut shown = menu.icon.borrow_mut();
        let recording = record::elapsed();
        // A recording always shows, even when the usual menu item is hidden.
        if recording.is_some() {
            return dress(shown.get_or_insert_with(|| icon(&menu.menu)), menu, recording);
        }
        let settings = app::settings();
        if !settings.menu_bar {
            if let Some(old) = shown.take() {
                NSStatusBar::systemStatusBar().removeStatusItem(&old);
            }
        } else {
            dress(shown.get_or_insert_with(|| icon(&menu.menu)), menu, recording);
        }
        let key = settings.hotkey;
        if let Some(item) = &menu.record {
            let hint = NSString::from_str(&format!("Press {key} twice"));
            item.setSubtitle(Some(&hint));
            item.setAccessibilityHelp(Some(&hint));
        }
        let cap = *key.caps().last().unwrap();
        let mut mask = NSEventModifierFlags::empty();
        for (on, flag) in [
            (key.shift, NSEventModifierFlags::Shift),
            (key.option, NSEventModifierFlags::Option),
            (key.command, NSEventModifierFlags::Command),
            (key.control, NSEventModifierFlags::Control),
        ] {
            if on {
                mask |= flag;
            }
        }
        // AppKit represents function keys with a single private-use character.
        let function = cap.strip_prefix('F').and_then(|n| n.parse::<u32>().ok());
        let equivalent = match function {
            Some(n) => char::from_u32(NSF1FunctionKey + n - 1).unwrap().to_string(),
            None if cap == "Space" => " ".into(),
            None => cap.to_lowercase(),
        };
        menu.snip.setKeyEquivalent(&NSString::from_str(&equivalent));
        menu.snip.setKeyEquivalentModifierMask(mask);
    });
}

fn item(menu: &NSMenu, title: &str, action: Sel, key: &str) -> Retained<NSMenuItem> {
    let i = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(menu.mtm()),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    };
    menu.addItem(&i);
    i
}

fn submenu(main: &NSMenu, title: &str) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(main.mtm()), &NSString::from_str(title));
    let parent = NSMenuItem::new(main.mtm());
    parent.setSubmenu(Some(&menu));
    main.addItem(&parent);
    menu
}

pub fn install(mtm: MainThreadMarker) {
    let commands: Retained<Commands> = unsafe { msg_send![Commands::alloc(mtm), init] };
    let menu = NSMenu::new(mtm);
    let snip = item(&menu, "Snip", sel!(snip:), "");
    unsafe { snip.setTarget(Some(&commands)) };
    let record = record::available().then(|| {
        let record = item(&menu, "Record Screen", sel!(record:), "");
        unsafe { record.setTarget(Some(&commands)) };
        record
    });
    menu.addItem(&NSMenuItem::separatorItem(mtm));
    let main = NSMenu::new(mtm);
    let application = submenu(&main, "jshot");
    for m in [&menu, &application] {
        let settings = item(m, "Settings…", sel!(settings:), ",");
        unsafe { settings.setTarget(Some(&commands)) };
        m.addItem(&NSMenuItem::separatorItem(mtm));
        item(m, "Quit jshot", sel!(terminate:), "q");
    }
    let file = submenu(&main, "File");
    item(&file, "Close", sel!(performClose:), "w");
    let edit = submenu(&main, "Edit");
    item(&edit, "Undo", sel!(undo:), "z");
    item(&edit, "Redo", sel!(redo:), "z")
        .setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
    edit.addItem(&NSMenuItem::separatorItem(mtm));
    item(&edit, "Cut", sel!(cut:), "x");
    item(&edit, "Copy", sel!(copy:), "c");
    item(&edit, "Paste", sel!(paste:), "v");
    item(&edit, "Delete", sel!(delete:), "");
    item(&edit, "Select All", sel!(selectAll:), "a");
    NSApplication::sharedApplication(mtm).setMainMenu(Some(&main));
    MENU.with(|cell| {
        cell.get_or_init(|| Menu { icon: RefCell::new(None), menu, commands, snip, record });
    });
    refresh();
}
