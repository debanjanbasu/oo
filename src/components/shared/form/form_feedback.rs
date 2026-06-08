use dioxus::prelude::*;

#[derive(Clone, PartialEq, Eq)]
pub enum FeedbackKind {
    Success,
    Error,
}

#[derive(Clone, PartialEq, Eq, Props)]
pub struct FormFeedbackProps {
    pub kind: FeedbackKind,
    pub message: String,
    #[props(default = false)]
    pub dismissible: bool,
}

#[component]
pub fn FormFeedback(props: FormFeedbackProps) -> Element {
    let alert_class = match props.kind {
        FeedbackKind::Success => "alert alert-success",
        FeedbackKind::Error => "alert alert-error",
    };

    let icon_path = match props.kind {
        FeedbackKind::Success => "M9 12l2 2 4-4m6 2a9 9 0 11-18 0 9 9 0 0118 0z",
        FeedbackKind::Error => "M10 14l2-2m0 0l2-2m-2 2l-2-2m2 2l2 2m7-2a9 9 0 11-18 0 9 9 0 0118 0z",
    };

    rsx! {
        div {
            class: "{alert_class}",
            role: "alert",
            svg {
                "xmlns": "http://www.w3.org/2000/svg",
                class: "h-5 w-5 shrink-0 stroke-current",
                fill: "none",
                view_box: "0 0 24 24",
                path {
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    stroke_width: "2",
                    d: "{icon_path}",
                }
            }
            span { "{props.message}" }
            if props.dismissible {
                button {
                    class: "btn btn-ghost btn-xs",
                    onclick: |_| {},
                    "×"
                }
            }
        }
    }
}