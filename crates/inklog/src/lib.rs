//! Our log macros: `inklog::info!(panel, "loaded {n}")`.
//!
//! The first argument is the subsystem, one identifier from [`labels`]; any other fails to
//! compile. The label is the record's target, and the line goes through `log` like any other
//! crate's, under its one global level. `debug!` and `trace!` also compile to nothing unless the
//! `debug-log` feature is on.
//!
//! ```compile_fail
//! inklog::info!(pannel, "a misspelt label");
//! ```
//!
//! ```compile_fail
//! inklog::info!(pannel, "a misspelt label");
//! ```

#[doc(hidden)]
pub use log;

/// Whether `debug!` and `trace!` lines are built in.
#[doc(hidden)]
pub const VERBOSE: bool = cfg!(feature = "debug-log");

/// The subsystems that log. A label is the identifier of its constant, so the compiler checks
/// every call's.
#[allow(non_upper_case_globals)]
pub mod labels {
    macro_rules! labels {
        ($($label:ident)*) => { $(pub const $label: &str = stringify!($label);)* };
    }

    labels!(app page dashboard panel wifi link update clock fonts touch sensor heap bench);
}

/// One record to `log`. Use the level macros instead.
#[doc(hidden)]
#[macro_export]
macro_rules! record {
    ($level:ident, $label:ident, $($arg:tt)+) => {
        $crate::log::log!(
            target: $crate::labels::$label,
            $crate::log::Level::$level,
            $($arg)+
        )
    };
}

/// An error line.
#[macro_export]
macro_rules! error {
    ($label:ident, $($arg:tt)+) => { $crate::record!(Error, $label, $($arg)+) };
}

/// A warning line.
#[macro_export]
macro_rules! warn {
    ($label:ident, $($arg:tt)+) => { $crate::record!(Warn, $label, $($arg)+) };
}

/// An info line.
#[macro_export]
macro_rules! info {
    ($label:ident, $($arg:tt)+) => { $crate::record!(Info, $label, $($arg)+) };
}

/// A debug line, built only with `debug-log`.
#[macro_export]
macro_rules! debug {
    ($label:ident, $($arg:tt)+) => {
        if $crate::VERBOSE {
            $crate::record!(Debug, $label, $($arg)+)
        }
    };
}

/// A trace line, built only with `debug-log`.
#[macro_export]
macro_rules! trace {
    ($label:ident, $($arg:tt)+) => {
        if $crate::VERBOSE {
            $crate::record!(Trace, $label, $($arg)+)
        }
    };
}
