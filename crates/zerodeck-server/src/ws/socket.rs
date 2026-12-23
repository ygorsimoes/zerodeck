//! Per-connection WebSocket loop, call admission limits, and event fan-out.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket};
use serde_json::json;
use tokio::sync::{Semaphore, broadcast, mpsc};
use tokio::time::MissedTickBehavior;
use tracing::{debug, warn};
use zerodeck_core::LoaderEvent;
use zerodeck_plugin_host::PluginEvent;
use zerodeck_protocol::{WsCallPayload, WsClientMessage, WsServerMessage};

use crate::state::AppState;
use crate::ws::dispatch::dispatch_call;
use crate::ws::dispatch::is_replay_safe;
use crate::ws::errors::ws_error;
use crate::ws_sync::{CallAdmission, SyncReplayMode, SyncScope};

enum PluginRecv {
    Message(WsServerMessage),
    Lagged(u64),
}

async fn recv_plugin_event(rx: &mut Option<broadcast::Receiver<PluginEvent>>) -> PluginRecv {
    let Some(receiver) = rx.as_mut() else {
        return std::future::pending().await;
    };
    match receiver.recv().await {
        Ok(ev) => PluginRecv::Message(WsServerMessage::Event {
            event: "loader/plugin_event".to_owned(),
            args: vec![json!({
                "plugin": ev.plugin,
                "event": ev.event,
                "args": ev.args,
            })],
        }),
        Err(broadcast::error::RecvError::Lagged(skipped)) => {
            warn!(skipped, "WebSocket client lagged on plugin event broadcast");
            *receiver = receiver.resubscribe();
            PluginRecv::Lagged(skipped)
        }
        Err(broadcast::error::RecvError::Closed) => {
            *rx = None;
            std::future::pending().await
        }
    }
}

async fn recv_loader_event(
    state: &AppState,
    rx: &mut Option<broadcast::Receiver<LoaderEvent>>,
) -> WsServerMessage {
    let Some(receiver) = rx.as_mut() else {
        return std::future::pending().await;
    };
    match receiver.recv().await {
        Ok(LoaderEvent::PluginsChanged {
            revision,
            summaries,
        }) => crate::ws::dispatch::plugins_changed_event(revision, &summaries),
        Ok(LoaderEvent::PluginReloaded { plugin, directory }) => WsServerMessage::Event {
            event: "zerodeck/plugin_reloaded".to_owned(),
            args: vec![json!({ "plugin": plugin, "directory": directory })],
        },
        Ok(LoaderEvent::FrontendReloaded { plugin, directory }) => WsServerMessage::Event {
            event: "zerodeck/frontend_reloaded".to_owned(),
            args: vec![json!({ "plugin": plugin, "directory": directory })],
        },
        Err(broadcast::error::RecvError::Lagged(skipped)) => {
            warn!(skipped, "WebSocket client lagged on loader event broadcast");
            // Jump to tail before taking the snapshot: buffered events are older than the
            // fresh snapshot, and resubscribing avoids a drain loop under continuous flood.
            *receiver = receiver.resubscribe();
            let (revision, plugins) = state.inventory_snapshot();
            crate::ws::dispatch::plugins_changed_event_from_snapshot(
                revision, &plugins, true, skipped,
            )
        }
        Err(broadcast::error::RecvError::Closed) => {
            *rx = None;
            std::future::pending().await
        }
    }
}

fn resync_event(state: &AppState, source: &str, skipped: u64) -> WsServerMessage {
    let (revision, plugins) = state.inventory_snapshot();
    WsServerMessage::Event {
        event: "zerodeck/resync".to_owned(),
        args: vec![json!({
            "source": source,
            "skipped": skipped,
            "revision": revision,
            "plugins": serde_json::to_value(&plugins).unwrap_or_else(|_| json!([])),
        })],
    }
}

/// Drives one WebSocket client: inbound frames, spawned RPC replies, plugin/loader events, and
/// keepalive pings.
pub(crate) async fn handle_ws_socket(state: AppState, mut socket: WebSocket, scope: SyncScope) {
    debug!("WebSocket client connected");
    let (outbox, mut outbound) = mpsc::channel::<WsServerMessage>(64);
    let mut plugin_events = state.subscribe_plugin_events();
    let mut loader_events = state.subscribe_loader_events();
    let mut shutdown_rx = state.subscribe_shutdown();
    if *shutdown_rx.borrow() {
        let _ = socket.send(Message::Close(None)).await;
        return;
    }

    let mut keepalive = tokio::time::interval(state.config().ws_ping_interval);
    keepalive.set_missed_tick_behavior(MissedTickBehavior::Delay);
    keepalive.tick().await;
    let mut awaiting_pong = false;
    let limiter = CallLimiter::new(
        state.config().ws_max_in_flight_calls,
        state.config().ws_max_queued_calls,
    );

    loop {
        tokio::select! {
            inbound = socket.recv() => match inbound {
                Some(Ok(Message::Text(text))) => {
                    let rejections = handle_ws_text(&state, &scope, &limiter, &text, &outbox);
                    if send_frames(&mut socket, rejections).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Pong(_))) => awaiting_pong = false,
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(Message::Binary(_) | Message::Ping(_))) => {}
            },
            Some(reply) = outbound.recv() => {
                let Ok(encoded) = serde_json::to_string(&reply) else { continue };
                if socket.send(Message::Text(encoded.into())).await.is_err() {
                    break;
                }
            },
            event_msg = recv_plugin_event(&mut plugin_events) => {
                let msg = match event_msg {
                    PluginRecv::Message(msg) => msg,
                    PluginRecv::Lagged(skipped) => {
                        if let Some(loader_receiver) = loader_events.as_mut() {
                            *loader_receiver = loader_receiver.resubscribe();
                        }
                        resync_event(&state, "loader/plugin_event", skipped)
                    }
                };
                let Ok(encoded) = serde_json::to_string(&msg) else { continue };
                if socket.send(Message::Text(encoded.into())).await.is_err() {
                    break;
                }
            },
            loader_msg = recv_loader_event(&state, &mut loader_events) => {
                let Ok(encoded) = serde_json::to_string(&loader_msg) else { continue };
                if socket.send(Message::Text(encoded.into())).await.is_err() {
                    break;
                }
            },
            _ = keepalive.tick() => {
                if awaiting_pong {
                    warn!("WebSocket client missed keepalive pong; disconnecting");
                    break;
                }
                awaiting_pong = true;
                if socket.send(Message::Ping(Bytes::new())).await.is_err() {
                    break;
                }
            },
            res = shutdown_rx.changed() => {
                if res.is_err() || *shutdown_rx.borrow() {
                    let _ = socket.send(Message::Close(None)).await;
                    break;
                }
            },
        }
    }
    debug!("WebSocket client disconnected");
}

/// Per-connection bound on WebSocket calls: at most `in_flight` run at once and at most
/// `in_flight + queued` are pending (running or waiting for a slot). It never blocks the socket
/// loop, so keepalive pongs keep flowing while the queue is full.
#[derive(Debug, Clone)]
struct CallLimiter {
    permits: Arc<Semaphore>,
    pending: Arc<AtomicUsize>,
    capacity: usize,
}

impl CallLimiter {
    fn new(in_flight: usize, queued: usize) -> Self {
        let in_flight = in_flight.max(1);
        Self {
            permits: Arc::new(Semaphore::new(in_flight)),
            pending: Arc::new(AtomicUsize::new(0)),
            capacity: in_flight.saturating_add(queued),
        }
    }

    /// Reserves a pending slot, or `None` when the connection is at capacity.
    fn try_admit(&self) -> Option<PendingGuard> {
        self.pending
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |pending| {
                (pending < self.capacity).then_some(pending + 1)
            })
            .ok()
            .map(|_| PendingGuard {
                pending: Arc::clone(&self.pending),
            })
    }
}

/// Releases one pending slot of a [`CallLimiter`] when the call finishes (or is dropped).
#[derive(Debug)]
struct PendingGuard {
    pending: Arc<AtomicUsize>,
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.pending.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Handles one inbound text frame; returns the frames to send right away (calls rejected
/// because the connection is at capacity).
fn handle_ws_text(
    state: &AppState,
    scope: &SyncScope,
    limiter: &CallLimiter,
    text: &str,
    outbox: &mpsc::Sender<WsServerMessage>,
) -> Vec<WsServerMessage> {
    let mut rejections = Vec::new();
    let shutting_down = state.is_shutting_down();
    let mut admit = |call: WsCallPayload, mode: SyncReplayMode| {
        if shutting_down {
            rejections.push(ws_error(
                call.id,
                "WorkerStopped",
                "server is stopping",
                None,
            ));
            return;
        }
        match limiter.try_admit() {
            Some(guard) => spawn_ws_call(state, scope, limiter, guard, call, mode, outbox),
            None => rejections.push(ws_error(
                call.id,
                "TooManyPendingCalls",
                "too many pending calls on this connection",
                None,
            )),
        }
    };
    match WsClientMessage::from_json_str(text) {
        Ok(WsClientMessage::Call(call)) => admit(call, SyncReplayMode::Fresh),
        Ok(WsClientMessage::ReceivedResponse { id }) => {
            debug!(call_id = id, "client acknowledged response");
            state.ws_sync_cache().evict_id(scope, id);
        }
        Ok(WsClientMessage::FullSync { messages }) => {
            debug!(count = messages.len(), "replaying FULL_SYNC calls");
            for call in messages {
                let safe_to_execute = is_replay_safe(&call.route);
                admit(call, SyncReplayMode::Replay { safe_to_execute });
            }
        }
        Err(err) => {
            warn!(error = %err, "rejected malformed WebSocket frame");
        }
    }
    rejections
}

/// Sends frames on the socket in order, stopping at the first write error.
async fn send_frames(socket: &mut WebSocket, frames: Vec<WsServerMessage>) -> Result<(), ()> {
    for frame in frames {
        let Ok(encoded) = serde_json::to_string(&frame) else {
            continue;
        };
        socket
            .send(Message::Text(encoded.into()))
            .await
            .map_err(|_| ())?;
    }
    Ok(())
}

/// Install and uninstall are administration calls: they may download and extract an archive for
/// minutes. Cancelling one at the plugin-call deadline can leave a worker and inventory that
/// disagree with the restored tree, so they get their own budget.
pub(crate) fn call_timeout(config: &crate::state::ServerConfig, route: &str) -> Duration {
    match route {
        "loader/install_plugin" | "utilities/install_plugin" | "loader/uninstall_plugin" => {
            config.install_timeout
        }
        // The controller check runs a signed catalog refresh (120 s) and the typed resolver (60 s);
        // a plan may stage a release before it can bind the exact target.
        "zerodeck/system/check" => config.rpc_timeout.max(Duration::from_secs(180)),
        "zerodeck/system/plan" => config.rpc_timeout.max(Duration::from_secs(120)),
        _ => config.rpc_timeout,
    }
}

fn spawn_ws_call(
    state: &AppState,
    scope: &SyncScope,
    limiter: &CallLimiter,
    pending: PendingGuard,
    call: WsCallPayload,
    mode: SyncReplayMode,
    outbox: &mpsc::Sender<WsServerMessage>,
) {
    let state = state.clone();
    let scope = scope.clone();
    let permits = Arc::clone(&limiter.permits);
    let global_slots = state.global_call_slots();
    let outbox = outbox.clone();
    let cache = Arc::clone(state.ws_sync_cache());
    let timeout = call_timeout(state.config(), &call.route);
    let deadline = tokio::time::Instant::now() + timeout;
    let call_id = call.id;
    let route = call.route.clone();
    let send_timeout = state.config().rpc_timeout.min(Duration::from_secs(10));
    let task_guard = state.track_task();
    let replay_safe = is_replay_safe(&route);
    tokio::spawn(async move {
        let _task_guard = task_guard;
        let _pending = pending;
        if state.is_shutting_down() {
            let reply = ws_error(call_id, "WorkerStopped", "server is stopping", None);
            let _ = tokio::time::timeout(send_timeout, outbox.send(reply)).await;
            return;
        }
        let reply = if replay_safe {
            // Side-effect-free calls may be cancelled at the deadline: dropping them cannot
            // leave an applied mutation whose result is lost.
            let state_exec = state.clone();
            let permits_exec = Arc::clone(&permits);
            let global_exec = Arc::clone(&global_slots);
            let run_with_slots = move |c: WsCallPayload| {
                let state = state_exec.clone();
                let permits = Arc::clone(&permits_exec);
                let global_slots = Arc::clone(&global_exec);
                async move {
                    let exec = async {
                        let Ok(_permit) = permits.acquire_owned().await else {
                            return ws_error(call_id, "WorkerStopped", "server is stopping", None);
                        };
                        let Ok(_global) = global_slots.acquire_owned().await else {
                            return ws_error(call_id, "WorkerStopped", "server is stopping", None);
                        };
                        dispatch_call(state, c).await
                    };
                    match tokio::time::timeout_at(deadline, exec).await {
                        Ok(reply) => reply,
                        Err(_) => call_timeout_error(call_id, &route, timeout),
                    }
                }
            };
            match mode {
                SyncReplayMode::Fresh => cache.execute(scope, call, run_with_slots).await,
                SyncReplayMode::Replay { safe_to_execute } => {
                    cache
                        .execute_replay(scope, call, safe_to_execute, run_with_slots)
                        .await
                }
            }
        } else {
            // A potentially mutating call is separated from the client's wait budget. The
            // owning task keeps the cache entry, execution slots and result until `dispatch_call`
            // finishes. If the client times out, the timeout is returned to that caller (and
            // never cached as the mutation's result); the mutation still completes and updates
            // the cache entry for a later FULL_SYNC reconciliation.
            match cache.admit(scope, &call, mode) {
                CallAdmission::Completed(frame) => frame,
                CallAdmission::Waiting(mut rx) => {
                    match tokio::time::timeout_at(deadline, wait_for_cached_reply(&mut rx)).await {
                        Ok(Some(frame)) => frame,
                        Ok(None) => WsServerMessage::Discard { id: call_id },
                        Err(_) => call_timeout_error(call_id, &route, timeout),
                    }
                }
                CallAdmission::Leader(guard) => {
                    let mut rx = guard.subscribe();
                    let acquired = tokio::time::timeout_at(deadline, async {
                        let permit = permits.acquire_owned().await.ok()?;
                        let global = global_slots.acquire_owned().await.ok()?;
                        Some((permit, global))
                    })
                    .await;
                    match acquired {
                        Err(_) => call_timeout_error(call_id, &route, timeout),
                        Ok(None) => ws_error(call_id, "WorkerStopped", "server is stopping", None),
                        Ok(Some((permit, global))) => {
                            let exec_state = state.clone();
                            let inner_task_guard = exec_state.track_task();
                            tokio::spawn(async move {
                                let _permit = permit;
                                let _global = global;
                                let _task_guard = inner_task_guard;
                                let frame = dispatch_call(exec_state, call).await;
                                guard.finish(frame);
                            });
                            match tokio::time::timeout_at(deadline, wait_for_cached_reply(&mut rx))
                                .await
                            {
                                Ok(Some(frame)) => frame,
                                Ok(None) => WsServerMessage::Discard { id: call_id },
                                Err(_) => call_timeout_error(call_id, &route, timeout),
                            }
                        }
                    }
                }
            }
        };
        // Separate delivery deadline: a client that stops reading must not pin this task.
        let _ = tokio::time::timeout(send_timeout, outbox.send(reply)).await;
    });
}

fn call_timeout_error(call_id: u64, route: &str, timeout: Duration) -> WsServerMessage {
    ws_error(
        call_id,
        "CallTimeoutError",
        format!("call `{route}` did not finish within {timeout:?}"),
        None,
    )
}

async fn wait_for_cached_reply(
    rx: &mut tokio::sync::watch::Receiver<Option<WsServerMessage>>,
) -> Option<WsServerMessage> {
    loop {
        if let Some(frame) = rx.borrow().clone() {
            return Some(frame);
        }
        if rx.changed().await.is_err() {
            return rx.borrow().clone();
        }
    }
}
