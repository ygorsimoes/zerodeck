//! Typed QAM administration state and execution.

pub mod apply;
pub mod authorize;
pub mod check;
pub mod operation;
pub mod plan;

pub use apply::{operation_for, prepare_apply, record_operation, terminal_operation_path};
pub use authorize::{detect_authorization, mark_authorized};
pub use check::{check_updates, resolve_admin_plan, resolve_explicit_plan};
pub use operation::AdminOperationStore;
pub use plan::{AdminPlanStore, lock_admin_execution};
