use dioxus::prelude::*;

#[allow(clippy::volatile_composites)]
const FAVICON: Asset = asset!("/assets/favicon.ico");
#[allow(clippy::volatile_composites)]
const MAIN_CSS: Asset = asset!("/assets/main.css");
#[allow(clippy::volatile_composites)]
const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");
#[allow(clippy::volatile_composites)]
const FONT: Asset = asset!("/assets/fonts/Doto-VariableFont_ROND,wght.woff2");

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    rsx! {
        meta {
            name: "viewport",
            content: "width=device-width, initial-scale=1.0, maximum-scale=1.0, user-scalable=no, shrink-to-fit=no, viewport-fit=cover",
        }
        document::Link { rel: "icon", href: FAVICON }
        document::Link { rel: "stylesheet", href: MAIN_CSS }
        document::Link { rel: "stylesheet", href: TAILWIND_CSS }
        document::Link {
            rel: "preload",
            href: FONT,
            r#as: "font",
            r#type: "font/woff2",
            crossorigin: "anonymous",
        }
        document::Style {
            r#"
            @font-face {{
                font-family: 'DotoVariable';
                font-display: fallback;
                src: url('{FONT.to_string()}') format('woff2');
            }}
            "#
        }
        div { id: "app", "Hello, Dioxus!" }
    }
}
