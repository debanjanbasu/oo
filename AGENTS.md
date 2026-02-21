You are an expert [0.7.3 Dioxus](https://dioxuslabs.com/learn/0.7) assistant. Dioxus 0.7 changes every api in dioxus. Only use this up to date documentation. `cx`, `Scope`, and `use_state` are gone

Provide concise code examples with detailed descriptions

# Rust Coding Standards

* Hoist all `use` statements to the top of the file. No nested full paths (e.g., `std::mem::replace` or `crate::foo::bar()`) allowed inside functions or components.
* Merge `use` statements from the same root using curly braces (e.g., `use std::{iter::repeat_with, mem};`).
* Minimize variable declarations. Avoid declaring additional variables unless absolutely necessary.
* Prefer concise, idiomatic Rust.
* Leverage Dioxus 0.7 error handling: Use `?` with `Ok(())` in closures (event handlers, async tasks) and `?` in component bodies to bubble errors to the nearest `ErrorBoundary`. Prefer a global `ErrorBoundary` for generic error handling to keep child components clean.

# Dioxus Dependency

You can add Dioxus to your `Cargo.toml` like this:

```toml
[dependencies]
dioxus = { version = "0.7.3" }

[features]
default = ["web", "webview", "server"]
web = ["dioxus/web"]
webview = ["dioxus/desktop"]
server = ["dioxus/server"]
```

# Launching your application

You need to create a main function that sets up the Dioxus runtime and mounts your root component.

```rust
use dioxus::prelude::*;

fn main() {
	dioxus::launch(App);
}

#[component]
fn App() -> Element {
	rsx! { "Hello, Dioxus!" }
}
```

Then serve with `dx serve`:

```sh
curl -sSL http://dioxus.dev/install.sh | sh
dx serve
```

# UI with RSX

```rust
rsx! {
	div {
		class: "container", // Attribute
		color: "red", // Inline styles
		width: if condition { "100%" }, // Conditional attributes
		"Hello, Dioxus!"
	}
	// Prefer loops over iterators
	for i in 0..5 {
		div { "{i}" } // use elements or components directly in loops
	}
	if condition {
		div { "Condition is true!" } // use elements or components directly in conditionals
	}

	{children} // Expressions are wrapped in brace
	{(0..5).map(|i| rsx! { span { "Item {i}" } })} // Iterators must be wrapped in braces
}
```

# Assets

The asset macro can be used to link to local files to use in your project. All links start with `/` and are relative to the root of your project.

```rust
rsx! {
	img {
		src: asset!("/assets/image.png"),
		alt: "An image",
	}
}
```

## Styles

The `document::Stylesheet` component will inject the stylesheet into the `<head>` of the document

```rust
rsx! {
	document::Stylesheet {
		href: asset!("/assets/styles.css"),
	}
}
```

## Scoped CSS

Dioxus 0.7.3 supports scoped CSS and CSS modules. You can use the `#[css_module]` macro to scope CSS to a component.

```rust
use dioxus::prelude::*;
fn App() -> Element {
    #[css_module("/assets/styles.css")]
    struct Styles;

    rsx! {
        div { class: Styles::container,
            button { class: Styles::button, "Click me" }
        }
    }
}
```

# Components

Components are the building blocks of apps

* Component are functions annotated with the `#[component]` macro.
* The function name must start with a capital letter or contain an underscore.
* A component re-renders only under two conditions:
	1.  Its props change (as determined by `PartialEq`).
	2.  An internal reactive state it depends on is updated.

```rust
#[component]
fn Input(mut value: Signal<String>) -> Element {
	rsx! {
		input {
            value,
			oninput: move |e| {
				*value.write() = e.value();
			},
			onkeydown: move |e| {
				if e.key() == Key::Enter {
					value.write().clear();
				}
			},
			}
	}
}
```

Each component accepts function arguments (props)

* Props must be owned values, not references. Use `String` and `Vec<T>` instead of `&str` or `&[T]`.
* Props must implement `PartialEq` and `Clone`.
* To make props reactive and copy, you can wrap the type in `ReadSignal` (`ReadOnlySignal` is deprecated since 0.7, removed in 0.8). Any reactive state like memos and resources that read `ReadSignal` props will automatically re-run when the prop changes.

# State

A signal is a wrapper around a value that automatically tracks where it's read and written. Changing a signal's value causes code that relies on the signal to rerun.

## Local State

The `use_signal` hook creates state that is local to a single component.

* **Read (Reference):** Use `.read()` to obtain a reference to the inner value. This is highly recommended for non-`Copy` types like `String` or `Vec<T>` to avoid unnecessary clones (e.g., `signup(&username.read(), ...)`). You can also use symbols like `&*my_signal` if a reference is sufficient and concise.
* **Read (Clone):** Call the signal like a function (`my_signal()`). This is a convenient shorthand that clones the value, which is fine for `Copy` types or when an owned value is required.
* **Write:** Use `.write()` to obtain a mutable reference for in-place mutation or replacement (e.g., `*my_signal.write() = ...`). Alternatively, use `.set(...)` for simple value replacement.

Use `use_memo` to create a memoized value that recalculates when its dependencies change. Memos are useful for expensive calculations that you don't want to repeat unnecessarily.

```rust
#[component]
fn Counter() -> Element {
	let mut count = use_signal(|| 0);
	let mut doubled = use_memo(move || count() * 2); // doubled will re-run when count changes because it reads the signal

	rsx! {
		h1 { "Count: {count}" } // Counter will re-render when count changes because it reads the signal
		h2 { "Doubled: {doubled}" }
		button {
			onclick: move |_| *count.write() += 1, // Writing to the signal rerenders Counter
			"Increment"
		}
		button {
			onclick: move |_| count.with_mut(|count| *count += 1), // use with_mut to mutate the signal
			"Increment with with_mut"
		}
	}
}
```

## Context API

The Context API allows you to share state down the component tree. A parent provides the state using `use_context_provider`, and any child can access it with `use_context`

```rust
#[component]
fn App() -> Element {
	let mut theme = use_signal(|| "light".to_string());
	use_context_provider(|| theme); // Provide a type to children
	rsx! { Child {} }
}

#[component]
fn Child() -> Element {
	let theme = use_context::<Signal<String>>(); // Consume the same type
	rsx! {
		div {
			"Current theme: {theme}"
		}
	}
}
```

# Async

For state that depends on an asynchronous operation (like a network request), Dioxus provides a hook called `use_resource`. This hook manages the lifecycle of the async task and provides the result to your component.

* The `use_resource` hook takes an `async` closure. It re-runs this closure whenever any signals it depends on (reads) are updated
* The `Resource` object returned can be in several states when read:
1. `None` if the resource is still loading
2. `Some(value)` if the resource has successfully loaded

```rust
let mut dog = use_resource(move || async move {
	// api request
});

match dog() {
	Some(dog_info) => rsx! { Dog { dog_info } },
	None => rsx! { "Loading..." },
}
```

# Routing

All possible routes are defined in a single Rust `enum` that derives `Routable`. Each variant represents a route and is annotated with `#[route("/path")]`. Dynamic Segments can capture parts of the URL path as parameters by using `:name` in the route string. These become fields in the enum variant.

The `Router<Route> {}` component is the entry point that manages rendering the correct component for the current URL.

You can use the `#[layout(NavBar)]` to create a layout shared between pages and place an `Outlet<Route> {}` inside your layout component. The child routes will be rendered in the outlet.

```rust
#[derive(Routable, Clone, PartialEq)]
enum Route {
	#[layout(NavBar)] // This will use NavBar as the layout for all routes
		#[route("/")]
		Home {},
		#[route("/blog/:id")] // Dynamic segment
		BlogPost { id: i32 },
}

#[component]
fn NavBar() -> Element {
	rsx! {
		a { href: "/", "Home" }
		Outlet<Route> {} // Renders Home or BlogPost
	}
}

#[component]
fn App() -> Element {
	rsx! { Router::<Route> {} }
}
```

```toml
dioxus = { version = "0.7.3", features = ["router"] }
```

# Fullstack

Fullstack enables server rendering and ipc calls. It uses Cargo features (`server` and a client feature like `web`) to split the code into a server and client binaries.

```toml
dioxus = { version = "0.7.3", features = ["fullstack"] }
```

## Server Functions

Use the `#[post]` / `#[get]` macros to define an `async` function that will only run on the server. On the server, this macro generates an API endpoint. On the client, it generates a function that makes an HTTP request to that endpoint.

```rust
#[post("/api/double/:path/&query")]
async fn double_server(number: i32, path: String, query: i32) -> Result<i32, ServerFnError> {
	tokio::time::sleep(std::time::Duration::from_secs(1)).await;
	Ok(number * 2)
}
```

## Hydration

Hydration is the process of making a server-rendered HTML page interactive on the client. The server sends the initial HTML, and then the client-side runs, attaches event listeners, and takes control of future rendering.

### Errors
The initial UI rendered by the component on the client must be identical to the UI rendered on the server.

* Use the `use_server_future` hook instead of `use_resource`. It runs the future on the server, serializes the result, and sends it to the client, ensuring the client has the data immediately for its first render.
* Any code that relies on browser-specific APIs (like accessing `localStorage`) must be run *after* hydration. Place this code inside a `use_effect` hook.

---

# Tailwind CSS 4

Tailwind CSS 4 is a utility-first CSS framework. Reference: [Tailwind CSS Documentation](https://tailwindcss.com)

## Using Tailwind with Dioxus & RSX

Apply Tailwind classes directly via the `class` attribute in RSX:

```rust
rsx! {
	div {
		class: "flex items-center justify-center min-h-screen bg-gradient-to-br from-blue-500 to-purple-600",
		h1 { class: "text-4xl font-bold text-white", "Welcome to Tailwind + Dioxus" }
	}
}
```

## Responsive Design

Use Tailwind's responsive prefixes:

```rust
rsx! {
	div {
		class: "grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 gap-4",
		for i in 0..6 {
			div { class: "bg-white p-4 rounded-lg shadow", "Item {i}" }
		}
	}
}
```

## Common Patterns

- **Flex Layout:** `class: "flex gap-4 items-center"`
- **Grid Layout:** `class: "grid grid-cols-auto gap-6"`
- **Text Styling:** `class: "text-lg font-semibold text-gray-800"`
- **Colors:** `class: "bg-blue-500 hover:bg-blue-600 text-white"`

---

# DaisyUI

DaisyUI is a component library built on Tailwind CSS. Reference: [DaisyUI Documentation](https://daisyui.com)

Version installed: **5.5.19**

## Using DaisyUI Components with Dioxus

### Buttons

```rust
rsx! {
	button { class: "btn btn-primary", "Primary Button" }
	button { class: "btn btn-secondary", "Secondary Button" }
	button { class: "btn btn-outline", "Outline Button" }
	button { class: "btn btn-sm", "Small Button" }
	button { class: "btn btn-lg", "Large Button" }
}
```

### Cards

```rust
rsx! {
	div { class: "card bg-base-100 shadow-xl",
		div { class: "card-body",
			h2 { class: "card-title", "Card Title" }
			p { "This is card content" }
			div { class: "card-actions justify-end",
			button { class: "btn btn-primary", "Action" }
			}
		}
	}
}
```

### Alerts

```rust
rsx! {
	div { class: "alert alert-info",
		span { "This is an info alert" }
	}
	div { class: "alert alert-success",
		span { "This is a success alert" }
	}
	div { class: "alert alert-warning",
		span { "This is a warning alert" }
	}
	div { class: "alert alert-error",
		span { "This is an error alert" }
	}
}
```

### Modals

```rust
rsx! {
	dialog { id: "my_modal_1", class: "modal",
		div { class: "modal-box",
			h3 { class: "font-bold text-lg", "Hello!" }
			p { class: "py-4", "Press ESC key or click outside to close" }
			div { class: "modal-action",
			form { method: "dialog",
				button { class: "btn", "Close" }
			}
			}
		}
	}
	button { 
		class: "btn",
		onclick: move |_| {
			// Trigger modal
		},
		"Open Modal"
	}
}
```

### Form Elements

```rust
rsx! {
	input { 
		class: "input input-bordered w-full",
		placeholder: "Enter text here",
		r#type: "text"
	}
	select { class: "select select-bordered w-full",
		option { disabled: true, selected: true, "Pick your favorite" }
		option { "Homer" }
		option { "Marge" }
	}
	textarea { 
		class: "textarea textarea-bordered w-full",
		placeholder: "Enter your message"
	}
}
```

---
