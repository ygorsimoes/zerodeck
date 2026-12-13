//! Typed administration seam used by the QAM WebSocket routes.

use std::future::Future;
use std::pin::Pin;

use thiserror::Error;
use uuid::Uuid;
use zerodeck_protocol::{AdminAction, AdminCheckResult, AdminOperation, AdminPlan, SystemStatus};

/// Boxed future used by the administration backend.
pub type AdminFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, AdminError>> + Send + 'a>>;

/// Why one typed administration request could not be served.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AdminError {
    /// The daemon was not started with an administration backend.
    #[error("QAM administration is unavailable")]
    Unavailable,
    /// A privileged action needs an OS-mediated approval first.
    #[error("administrative authorization is required: {command}")]
    AuthorizationRequired {
        /// Exact safe command to hand to the operator.
        command: String,
    },
    /// The request was structurally valid but rejected.
    #[error("{0}")]
    Rejected(String),
}

/// Backend implemented by the daemon; tests inject a fake.
pub trait AdminBackend: Send + Sync + std::fmt::Debug {
    fn status(&self) -> AdminFuture<'_, SystemStatus>;
    fn check(&self) -> AdminFuture<'_, AdminCheckResult>;
    fn plan(&self, action: AdminAction) -> AdminFuture<'_, AdminPlan>;
    fn authorize(&self, plan_id: Uuid) -> AdminFuture<'_, AdminPlan>;
    fn apply(&self, plan_id: Uuid) -> AdminFuture<'_, AdminOperation>;
    fn operation(&self, id: Uuid) -> AdminFuture<'_, Option<AdminOperation>>;
    fn cancel(&self, plan_id: Uuid) -> AdminFuture<'_, bool>;
    fn uninstall(&self, plan_id: Uuid) -> AdminFuture<'_, AdminOperation>;
}
