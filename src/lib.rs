//! Minimal GPUI window for `oo`.

pub mod shortcuts;

#[cfg(not(target_family = "wasm"))]
use gpui_platform::application;
use gpui::{rgb, App, Bounds, Context, Window, WindowBounds, WindowOptions, div, prelude::*, px, size};

#[cfg(target_family = "wasm")]
use gpui_platform::WebBackendPreference;

#[cfg(not(target_family = "wasm"))]
/// Native entry: create the default platform and run.
pub fn run() {
    application().run(app_setup);
}

/// Web entry: create the web platform, run embedded, keep the handle alive.
/// Mirrors gpui's hello_web example — the ApplicationHandle must live for the
/// page lifetime or the event loop is torn down.
#[cfg(target_family = "wasm")]
pub fn run() {
    use std::cell::RefCell;
    thread_local! {
        static APPLICATION: RefCell<Option<gpui::ApplicationHandle>> = RefCell::new(None);
    }
    gpui_platform::web_init();
    let handle = gpui_platform::application_with_web_backend(WebBackendPreference::Auto).run_embedded(app_setup);
    APPLICATION.with(|cell| *cell.borrow_mut() = Some(handle));
}

/// Shared app initialisation: fonts, shortcuts, window, activation.
fn app_setup(cx: &mut App) {
    load_font(cx);
    shortcuts::register(cx);
    let bounds = Bounds::centered(None, size(px(320.), px(200.)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..Default::default()
        },
        |_, cx| cx.new(|_| Root),
    )
    .detach_and_log_err(cx);
    cx.activate(true);
}

/// Bundled 3270 font (IBM 3270, OFL). Registers it so text can use it.
fn load_font(cx: &App) {
    let bytes: &[u8] = include_bytes!("../assets/fonts/3270/3270-Regular.otf");
    drop(cx.text_system().add_fonts(vec![bytes.into()]));
}

struct Root;

impl Render for Root {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .size_full()
            .font_family("IBM 3270")
            .text_color(rgb(0xffa500)) // orange text
            .child("oo")
    }
}
