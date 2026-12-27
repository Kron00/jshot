//! Keep the menu bar item alive even when there are no windows.
use super::{settings, symbol, sys};
use crate::mac::app;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::cell::OnceCell;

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
    _status: Retained<NSStatusItem>,
    _commands: Retained<Commands>,
    snip: Retained<NSMenuItem>,
}

thread_local! {
    static MENU: OnceCell<Menu> = const { OnceCell::new() };
}

pub fn refresh() {
    MENU.with(|menu| {
        let Some(menu) = menu.get() else { return };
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
    let status = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = status.button(mtm) {
        button.setImage(Some(&symbol("viewfinder", "jshot")));
        button.setAccessibilityLabel(Some(ns_string!("jshot")));
    }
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
    status.setMenu(Some(&menu));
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
        cell.get_or_init(|| Menu { _status: status, _commands: commands, snip });
    });
    refresh();
}
