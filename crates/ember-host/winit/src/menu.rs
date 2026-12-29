//! The Mac's application menu, which winit makes. Its Quit (Cmd+Q) ends
//! the program at once: no question about unsaved work, no last frame
//! for a game to save in. Here it closes the window instead, which asks
//! or saves as the window's own button does.

use objc2::rc::Retained;
use objc2::sel;
use objc2_app_kit::{NSApplication, NSMenuItem, NSView};
use objc2_foundation::MainThreadMarker;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// Make the menu's Quit close `window`.
pub fn quit_asks(window: &Window) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    // SAFETY: the handle of a living winit window is its NSView, and
    // this is the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let (Some(target), Some(item)) = (view.window(), quit_item(mtm)) else {
        return;
    };
    // SAFETY: NSWindow answers `performClose:`. The item does not own
    // its target (AppKit keeps it weakly).
    unsafe {
        item.setAction(Some(sel!(performClose:)));
        item.setTarget(Some(&target));
    }
}

/// The item that would end the program.
fn quit_item(mtm: MainThreadMarker) -> Option<Retained<NSMenuItem>> {
    // SAFETY: reading the application's menus on the main thread.
    unsafe {
        let bar = NSApplication::sharedApplication(mtm).mainMenu()?;
        bar.itemArray()
            .iter()
            .filter_map(|top| top.submenu())
            .flat_map(|menu| menu.itemArray().to_vec_retained())
            .find(|item| item.action() == Some(sel!(terminate:)))
    }
}
