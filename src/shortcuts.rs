//! Keyboard shortcuts and app menu.
//!
//! Single source of truth: every command the app exposes lives here as an
//! [`Action`], gets a keybinding in [`bindings`], and a menu entry in [`menus`].
//! Adding a command means adding it in all three places below — the keyboard
//! and the menu bar then stay consistent by construction.

use gpui::{Action, App, KeyBinding, Menu, MenuItem};


// --- Commands -----------------------------------------------------------
//
// Each entry is a unit action. Names are namespaced `oo::<Name>`. Declared
// manually (not via `actions!`) so we can derive `Eq` alongside `PartialEq`
// and satisfy the crate's lint stack.

/// Quit the application.
#[derive(Clone, Copy, PartialEq, Eq, Default, std::fmt::Debug, Action)]
#[action(namespace = oo)]
pub struct Quit;

/// Close the active window.
#[derive(Clone, Copy, PartialEq, Eq, Default, std::fmt::Debug, Action)]
#[action(namespace = oo)]
pub struct CloseWindow;

// --- Keybindings --------------------------------------------------------
//
// Keystroke strings use gpui's syntax: modifiers joined with `-`, the key last.
// `secondary-` maps to Cmd on macOS and Ctrl elsewhere.

/// All keybindings the app registers.
#[must_use]
pub fn bindings() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]
}

// --- Menus --------------------------------------------------------------
//
// The first menu becomes the application menu on macOS. Key equivalents shown
// here are display-only; the actual dispatch comes from `bindings()`.

/// The app menu bar.
#[must_use]
pub fn menus() -> Vec<Menu> {
    vec![Menu::new("oo").items(vec![
        MenuItem::action("Quit oo", Quit),
        MenuItem::separator(),
        MenuItem::action("Close Window", CloseWindow),
    ])]
}

// --- Registration -------------------------------------------------------
/// Wire up actions, keybindings, menus, and global handlers.
///
/// Call once during app setup, before any window opens.
pub fn register(cx: &mut App) {
    cx.bind_keys(bindings());
    cx.set_menus(menus());

    // Global handlers run when no focused element claims the action.
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(window) = cx.active_window() {
            drop(window.update(cx, |_, window, _| window.remove_window()));
        }
    });
}