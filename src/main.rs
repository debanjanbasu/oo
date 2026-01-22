use dioxus::prelude::*;

#[allow(clippy::volatile_composites)]
const FAVICON: Asset = asset!("/assets/favicon.ico");
#[allow(clippy::volatile_composites)]
const MAIN_CSS: Asset = asset!("/assets/main.css");
#[allow(clippy::volatile_composites)]
const TAILWIND_CSS: Asset = asset!("/assets/tailwind.css");
#[allow(clippy::volatile_composites)]
const FONT_COLLECTION: Asset = asset!("/assets/fonts/Rajdhani.woff2");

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
            href: FONT_COLLECTION,
            r#as: "font",
            r#type: "font/woff2",
            crossorigin: "anonymous",
        }
        document::Style {
            r"
            @font-face {{
                font-family: 'Rajdhani';
                font-style: normal;
                font-weight: 300;
                font-display: swap;
                src: url('{FONT_COLLECTION}#Rajdhani-Light') format('woff2');
            }}
            @font-face {{
                font-family: 'Rajdhani';
                font-style: normal;
                font-weight: 400;
                font-display: swap;
                src: url('{FONT_COLLECTION}#Rajdhani-Regular') format('woff2');
            }}
            @font-face {{
                font-family: 'Rajdhani';
                font-style: normal;
                font-weight: 500;
                font-display: swap;
                src: url('{FONT_COLLECTION}#Rajdhani-Medium') format('woff2');
            }}
            @font-face {{
                font-family: 'Rajdhani';
                font-style: normal;
                font-weight: 600;
                font-display: swap;
                src: url('{FONT_COLLECTION}#Rajdhani-SemiBold') format('woff2');
            }}
            @font-face {{
                font-family: 'Rajdhani';
                font-style: normal;
                font-weight: 700;
                font-display: swap;
                src: url('{FONT_COLLECTION}#Rajdhani-Bold') format('woff2');
            }}
            "
        }
        div { id: "app", "Hello, Dioxus!" }
    }
}
