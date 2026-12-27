//! The menu bar item, which can be hidden, and the menus behind the shortcuts.
use super::{settings, symbol, sys};
use crate::mac::app;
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

        #[unsafe(method(settings:))]
        fn settings(&self, _: &AnyObject) { settings::show(self.mtm()); }
    }
);

struct Menu {
    /// In the menu bar while this is there.
    icon: RefCell<Option<Retained<NSStatusItem>>>,
    menu: Retained<NSMenu>,
    _commands: Retained<Commands>,
    snip: Retained<NSMenuItem>,
}

thread_local! {
    static MENU: OnceCell<Menu> = const { OnceCell::new() };
}

fn icon(menu: &NSMenu) -> Retained<NSStatusItem> {
    let icon = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = icon.button(menu.mtm()) {
        button.setImage(Some(&symbol("viewfinder", "jshot")));
        button.setAccessibilityLabel(Some(ns_string!("jshot")));
    }
    icon.setMenu(Some(menu));
    icon
}

/// Brings the menu bar in line with the settings.
pub fn refresh() {
    MENU.with(|menu| {
        let Some(menu) = menu.get() else { return };
        let mut shown = menu.icon.borrow_mut();
        if !app::settings().menu_bar {
            if let Some(old) = shown.take() {
                NSStatusBar::systemStatusBar().removeStatusItem(&old);
            }
        } else if shown.is_none() {
            *shown = Some(icon(&menu.menu));
        }
        let key = app::settings().hotkey;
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
        if cap.len() == 1 {
            menu.snip.setTitle(ns_string!("Snip"));
            menu.snip.setKeyEquivalent(&NSString::from_str(&cap.to_lowercase()));
            menu.snip.setKeyEquivalentModifierMask(mask);
        } else {
            menu.snip.setKeyEquivalent(ns_string!(""));
            menu.snip.setTitle(&NSString::from_str(&format!("Snip     {key}")));
        }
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
        cell.get_or_init(|| Menu { icon: RefCell::new(None), menu, _commands: commands, snip });
    });
    refresh();
}
