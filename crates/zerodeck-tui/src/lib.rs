//! Terminal dashboard for `ZeroDeck`.
//!
//! This crate is a leaf: it renders the status, diagnostics, QAM, logs and actions collected by the
//! `zerodeck` binary and never depends on any other internal `ZeroDeck` crate.

#![forbid(unsafe_code)]

pub mod app;
pub mod model;
pub mod run;
pub mod theme;
pub mod ui;

pub use app::{App, Tab};
pub use model::{
    Action, CandidateState, CheckStatus, ControllerStatus, DoctorCheck, DoctorReport, Load,
    Pending, Preview, PublicStatus, QamStatus, ReleaseCandidate, Status, UpdateCheck,
};
pub use run::{Backend, NOT_A_TERMINAL_MESSAGE};
pub use theme::Theme;
pub use ui::render_app;
