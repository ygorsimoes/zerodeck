use std::time::Duration;

use thiserror::Error;
use zerodeck_platform::PlatformError;

/// Errors produced when spawning, communicating with, or stopping plugin workers.
#[derive(Debug, Error)]
pub enum HostError {
    /// Plugin is passive (`main.py` absent) and does not run a backend worker.
    #[error("plugin `{0}` is passive and has no backend worker")]
    PassivePlugin(String),

    /// Target plugin is not registered in the supervisor.
    #[error("plugin `{0}` is not loaded")]
    PluginNotFound(String),

    /// Plugin tripped the crash-loop circuit breaker and is in the `Failed` state.
    #[error("plugin `{0}` failed repeatedly and is stopped")]
    PluginFailed(String),

    /// Caller attempted to invoke a private `_`-prefixed plugin method.
    #[error("cannot call private plugin method `{0}`")]
    InvalidMethodName(String),

    /// Worker stopped or crashed while a call was in flight or during backoff.
    #[error("plugin worker stopped before completing call")]
    WorkerStopped,

    /// A plugin call did not finish within the configured call timeout.
    ///
    /// The worker is not restarted: the request may still be running inside it.
    #[error("plugin call `{method}` did not finish within {timeout:?}")]
    CallTimeout { method: String, timeout: Duration },

    /// Worker emitted an IPC line exceeding the maximum allowed frame size.
    #[error("plugin worker IPC frame exceeded maximum size")]
    FrameTooLarge,

    /// A caller tried to send a plugin call larger than the IPC line limit.
    #[error("plugin call `{method}` exceeds the {max_bytes}-byte IPC limit")]
    CallTooLarge { method: String, max_bytes: usize },

    /// Worker did not complete startup within the configured timeout.
    #[error("plugin worker startup timed out")]
    StartupTimeout,

    /// A worker could not complete startup or failed during its startup observation window.
    #[error("plugin worker failed to start: {0}")]
    StartupFailed(String),

    /// The requested readiness check applies to a different plugin generation.
    #[error("plugin worker belongs to a different generation")]
    GenerationMismatch,

    /// Privileged execution was refused because the plugin code is not root controlled.
    #[error("{0}")]
    UnsafeRootPlugin(zerodeck_platform::OwnershipViolation),

    /// A `"root"` plugin declared a native backend, which is never launched privileged.
    #[error("plugin `{0}` cannot use a native backend with the `root` flag")]
    NativeRootPlugin(String),

    /// A `"root"` plugin was refused because the daemon itself runs without privileges.
    #[error(
        "plugin `{0}` declares the `root` flag, but this daemon runs without privileges and cannot grant them"
    )]
    RootPluginRequiresPrivileges(String),

    /// Worker returned a structured exception for an RPC invocation.
    #[error("plugin call failed ({name}): {message}")]
    PluginCallFailed {
        name: String,
        message: String,
        traceback: Option<String>,
    },

    /// Worker process failed to spawn or exited unexpectedly.
    #[error("worker process error for `{plugin}`: {source}")]
    ProcessIo {
        plugin: String,
        #[source]
        source: std::io::Error,
    },

    /// Platform path, directory ownership, or privilege resolution error.
    #[error(transparent)]
    Platform(#[from] PlatformError),

    /// IPC protocol serialization/deserialization error.
    #[error(transparent)]
    Protocol(#[from] zerodeck_protocol::ProtocolError),
}
