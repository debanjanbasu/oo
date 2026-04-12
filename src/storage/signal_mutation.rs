//! Small shared macros for status-signal mutation patterns.

macro_rules! set_signal_state {
    ($signal:ident, $value:expr) => {{
        *$signal.write() = $value;
    }};
}

macro_rules! mutate_signal_state {
    ($signal:ident, $state:ident => $body:block) => {{
        $signal.with_mut(|$state| $body);
    }};
}

pub(crate) use mutate_signal_state;
pub(crate) use set_signal_state;
