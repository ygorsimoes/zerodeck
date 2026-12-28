/**
 * WebSocket RPC router for the page-to-daemon protocol.
 *
 * Owns reconnecting transport, auth token refresh, call ids, per-route deadlines, FULL_SYNC replay
 * and the at-most-once/indeterminate-outcome boundary. Server frames are untrusted input parsed by
 * {@link parseServerMessage}; a call whose outcome cannot be confirmed rejects with
 * {@link IndeterminateOutcomeError} instead of being retried blindly.
 */

/** Integer wire discriminators shared with the daemon's WebSocket frame protocol. */
export const MessageType = {
  Error: -1,
  Call: 0,
  Reply: 1,
  Discard: 2,
  ReceivedResponse: 3,
  FullSync: 4,
  Event: 5,
} as const;

/** Union of the numeric {@link MessageType} discriminator values. */
export type MessageType = (typeof MessageType)[keyof typeof MessageType];

/**
 * Capability advertised by `/auth/token` when `FULL_SYNC` replays use at-most-once semantics for
 * potentially mutating calls.
 */
export const FULL_SYNC_AT_MOST_ONCE = 'full-sync-at-most-once';
/** Structured QAM lifecycle fields are available in status and confirmations. */
export const QAM_STATUS_V2 = 'qam-status-v2';
/** Typed QAM administration routes are available. */
export const QAM_ADMIN_V1 = 'qam-admin-v1';

/** Auth token plus the daemon capabilities announced alongside it. */
export interface AuthInfo {
  token: string;
  capabilities: string[];
}

/** Parses the `/auth/token` body and its capability header into an {@link AuthInfo}. */
export function parseAuthResponse(token: string, capabilitiesHeader: string | null): AuthInfo {
  const capabilities =
    capabilitiesHeader === null
      ? []
      : capabilitiesHeader
          .split(',')
          .map((capability) => capability.trim())
          .filter((capability) => capability.length > 0);
  return { token, capabilities };
}

/** Returns true when the daemon advertised `capability`. */
export function supportsCapability(info: AuthInfo, capability: string): boolean {
  return info.capabilities.includes(capability);
}

/**
 * Rejection for a call that was sent before a disconnect and whose outcome the daemon cannot
 * confirm. Callers must refresh state instead of assuming the call did or did not happen.
 */
export class IndeterminateOutcomeError extends Error {
  readonly code = 'IndeterminateCallOutcome';

  constructor(message: string) {
    super(message);
    this.name = 'IndeterminateOutcomeError';
  }
}

/**
 * Rejection for a call that timed out locally before any frame was handed to a socket. The daemon
 * never saw the call, so retrying is safe.
 */
export class LocalCallTimeoutError extends Error {
  readonly code = 'LocalCallTimeout';

  constructor(message: string) {
    super(message);
    this.name = 'LocalCallTimeoutError';
  }
}

/** Observable connection state for callers that must react to real open/close transitions. */
export interface ConnectionMonitor {
  isConnected(): boolean;
  subscribeConnection(listener: (connected: boolean) => void): () => void;
}

/** Page-to-daemon RPC call frame; `args` are already serialized and frozen. */
export interface CallMessage {
  type: typeof MessageType.Call;
  args: unknown[];
  route: string;
  id: number;
}

/** Daemon reply frame that settles one pending call with its result. */
export interface ReplyMessage {
  type: typeof MessageType.Reply;
  result: unknown;
  id: number;
}

/** Daemon frame confirming a call will never be answered. */
export interface DiscardMessage {
  type: typeof MessageType.Discard;
  id: number;
}

/** Acknowledgement that a reply/error/discard was received so the daemon can evict its entry. */
export interface ReceivedResponseMessage {
  type: typeof MessageType.ReceivedResponse;
  id: number;
}

/** Replay frame sent after reconnect; empty unless the daemon advertised at-most-once replay. */
export interface FullSyncMessage {
  type: typeof MessageType.FullSync;
  messages: CallMessage[];
}

/** Daemon error frame carrying the backend error name, message and optional traceback. */
export interface ErrorMessage {
  type: typeof MessageType.Error;
  error: { name: string; error: string; traceback: string | null };
  id: number;
}

/** Daemon-pushed event frame delivered to listeners registered for `event`. */
export interface EventMessage {
  type: typeof MessageType.Event;
  event: string;
  args: unknown[];
}

type MessageToBackend = CallMessage | ReceivedResponseMessage | FullSyncMessage;
/** Validated frames the page accepts from the daemon. */
export type MessageFromBackend = ReplyMessage | ErrorMessage | DiscardMessage | EventMessage;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/**
 * Call ids cross the wire as unsigned 64-bit integers, but JavaScript numbers cannot represent all of
 * them. A frame outside the safe range cannot address a call this client created, so it is ignored
 * instead of settling the wrong one.
 */
function isFrameId(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
}

function errorFromUnknown(error: unknown, fallback: string): Error {
  if (error instanceof Error) return error;
  if (typeof error === 'string' && error.length > 0) return new Error(error);
  return new Error(fallback);
}

function connectionErrorFromEvent(event: unknown): Error {
  if (isRecord(event)) {
    const { error, message } = event;
    if (error instanceof Error) return error;
    if (typeof message === 'string' && message.length > 0) return new Error(message);
  }
  return new Error('WebSocket connection error');
}

function freezeJsonValue(value: unknown): void {
  if (value === null || typeof value !== 'object') return;
  if (Object.isFrozen(value)) return;
  Object.freeze(value);
  for (const child of Object.values(value)) {
    freezeJsonValue(child);
  }
}

/**
 * Serializes call arguments immediately so later caller mutations cannot alter a queued or replayed
 * frame. The parsed copy is frozen and is the exact JSON value that will cross the wire.
 */
function snapshotCallArgs(route: string, args: unknown[]): unknown[] {
  let encoded: string | undefined;
  try {
    encoded = JSON.stringify(args);
  } catch (err: unknown) {
    const reason = err instanceof Error ? err.message : String(err);
    throw new TypeError(`Call ${route} arguments could not be serialized: ${reason}`);
  }
  if (typeof encoded !== 'string') {
    throw new TypeError(`Call ${route} arguments could not be serialized`);
  }
  const snapshot: unknown = JSON.parse(encoded);
  if (!Array.isArray(snapshot)) {
    throw new TypeError(`Call ${route} arguments could not be serialized to an array`);
  }
  freezeJsonValue(snapshot);
  return snapshot;
}

/**
 * Validates one server frame at the untrusted ingress boundary.
 *
 * Returns `null` for malformed JSON, a client-only direction, an id outside the safe integer range
 * or a missing required field. Unknown discriminators are ignored, not rejected, so a newer daemon
 * can add frames without breaking an older page. The caller must never settle a pending call from a
 * `null` result: an unparsable reply leaves the call's outcome unknown, which is safer than guessing.
 */
export function parseServerMessage(raw: string): MessageFromBackend | null {
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return null;
  }
  if (!isRecord(value) || typeof value.type !== 'number' || !Number.isInteger(value.type)) {
    return null;
  }
  switch (value.type) {
    case MessageType.Reply:
      if (!isFrameId(value.id) || !Object.hasOwn(value, 'result')) return null;
      return { type: MessageType.Reply, id: value.id, result: value.result };
    case MessageType.Discard:
      if (!isFrameId(value.id)) return null;
      return { type: MessageType.Discard, id: value.id };
    case MessageType.Error: {
      const error = value.error;
      if (!isFrameId(value.id) || !isRecord(error)) return null;
      const { name, error: message, traceback } = error;
      if (typeof name !== 'string' || typeof message !== 'string') return null;
      if (traceback !== undefined && traceback !== null && typeof traceback !== 'string') {
        return null;
      }
      return {
        type: MessageType.Error,
        id: value.id,
        error: { name, error: message, traceback: traceback ?? null },
      };
    }
    case MessageType.Event:
      if (typeof value.event !== 'string' || !Array.isArray(value.args)) return null;
      return { type: MessageType.Event, event: value.event, args: value.args };
    default:
      // CALL/FULL_SYNC/RECEIVED_RESPONSE travel the other way; unknown future frames are skipped.
      return null;
  }
}

/** Minimal socket surface the router needs; tests inject a fake. */
export interface WebSocketLike {
  readonly readyState: number;
  addEventListener(type: string, listener: (event: unknown) => void): void;
  send(data: string): void;
  close?(): void;
}

/** Transport, timeout, reconnect and session options for {@link WSRouter}. */
export interface WSRouterOptions {
  baseUrl?: string;
  /** Delay before the first reconnect attempt; doubles after each attempt that never opens. */
  reconnectDelayMs?: number;
  /** Upper bound for the exponential reconnect backoff. */
  maxReconnectDelayMs?: number;
  /** Symmetric jitter ratio `[0, 1]` applied to reconnect backoff delays. Defaults to `0.2`. */
  reconnectJitterRatio?: number;
  /** Random generator `[0, 1)` used to jitter reconnect delays (injectable for tests). */
  random?: () => number;
  /**
   * Timer used to schedule reconnects (injectable for tests). May return a cancel function;
   * stop() calls it and also ignores stale callbacks that still fire.
   */
  schedule?: (callback: () => void, delayMs: number) => (() => void) | undefined;
  createSocket?: (url: string) => WebSocketLike;
  /** Fetches a fresh auth token before each reconnect; the daemon issues a new one on restart. */
  refreshAuthToken?: (signal: AbortSignal) => Promise<string | AuthInfo>;
  /**
   * Rejects an auth token refresh that does not settle within this many milliseconds and retries
   * through the reconnect backoff. Defaults to `10_000` ms (`0` disables it).
   */
  authTimeoutMs?: number;
  /**
   * Rejects a socket whose handshake does not open within this many milliseconds. This deadline
   * is separate from RPC call timeouts. Defaults to `10_000` ms (`0` disables it).
   */
  handshakeTimeoutMs?: number;
  /**
   * Rejects a call that has not been answered within this many milliseconds. Defaults to
   * `65_000` ms (`0` disables the default timeout). The server `rpc_timeout` is 60 s, so the page
   * deadline stays above the daemon budget and lets the server answer before the client aborts.
   */
  callTimeoutMs?: number;
  /**
   * Per-route timeout overrides in milliseconds (`0` disables the timeout for that route).
   * Merged onto {@link DEFAULT_ROUTE_TIMEOUTS_MS}.
   */
  routeTimeoutsMs?: Record<string, number>;
  /**
   * Maximum number of concurrent pending calls kept in memory while active or offline.
   * Defaults to `256` (`0` disables the limit).
   */
  maxPendingCalls?: number;
  /**
   * Called after a connection opens and the FULL_SYNC plus queued CALL frames have been written to
   * the socket. It runs before the connect promise settles; the protocol has no server sync
   * confirmation frame to wait for.
   */
  onOpen?: () => void;
  /**
   * Identifies this page load to the daemon so its `FULL_SYNC` reply cache never mixes call ids
   * from another session. Defaults to a fresh `crypto.randomUUID()`.
   */
  sessionId?: string;
}

/**
 * Error reconstructed from a daemon error frame. The Python backend traceback is preserved on
 * `backendTraceback` and appended to `stack` without changing the error name/message contract.
 */
export class PyError extends Error {
  backendTraceback: string | null;

  constructor(name: string, message: string, traceback: string | null) {
    super(message);
    this.name = `Backend ${name}`;
    if (traceback) {
      this.stack = `${this.stack ?? ''}\n\n${traceback}`;
    }
    this.backendTraceback = traceback;
  }
}

interface PendingCall<T> {
  resolve: (value: T) => void;
  reject: (error: Error) => void;
  message: CallMessage;
  /** Whether a `CALL` frame was written to an open socket at least once. */
  sent: boolean;
  timer?: ReturnType<typeof setTimeout>;
}

interface ConnectionAttempt {
  readonly socket: WebSocketLike;
  readonly generation: number;
  opened: boolean;
  settled: boolean;
  resolve: () => void;
  reject: (error: Error) => void;
  handshakeTimer?: ReturnType<typeof setTimeout>;
}

interface ReconnectTimer {
  readonly id: number;
  readonly generation: number;
  active: boolean;
  cancel?: () => void;
}

const WS_OPEN = 1;
// The daemon owns the real budgets (`ServerConfig`: 60 s RPC, 30 min install/uninstall). Page
// deadlines stay above them so a slow server reply is not turned into an indeterminate outcome by
// the client aborting first.
const SERVER_RPC_TIMEOUT_MS = 60_000;
const SERVER_INSTALL_TIMEOUT_MS = 30 * 60_000;
const CLIENT_DEADLINE_GRACE_MS = 5_000;
const DEFAULT_CALL_TIMEOUT_MS = SERVER_RPC_TIMEOUT_MS + CLIENT_DEADLINE_GRACE_MS;
const DEFAULT_AUTH_TIMEOUT_MS = 10_000;
const DEFAULT_HANDSHAKE_TIMEOUT_MS = 10_000;
const DEFAULT_ADMIN_CALL_TIMEOUT_MS = SERVER_INSTALL_TIMEOUT_MS + CLIENT_DEADLINE_GRACE_MS;
const DEFAULT_MAX_PENDING_CALLS = 256;
const DEFAULT_RECONNECT_JITTER_RATIO = 0.2;

/**
 * Per-route page deadlines. Every deadline stays above the daemon's own budget so the server can
 * answer before the client aborts and turns a slow reply into an indeterminate outcome.
 */
export const DEFAULT_ROUTE_TIMEOUTS_MS: Record<string, number> = {
  'loader/install_plugin': DEFAULT_ADMIN_CALL_TIMEOUT_MS,
  'utilities/install_plugin': DEFAULT_ADMIN_CALL_TIMEOUT_MS,
  'loader/uninstall_plugin': DEFAULT_ADMIN_CALL_TIMEOUT_MS,
  // These routes use the generic 60 s server RPC budget.
  'zerodeck/cef/confirm': DEFAULT_CALL_TIMEOUT_MS,
  'zerodeck/cef/heartbeat': DEFAULT_CALL_TIMEOUT_MS,
  'zerodeck/system/status': DEFAULT_CALL_TIMEOUT_MS,
  'zerodeck/system/apply': DEFAULT_CALL_TIMEOUT_MS,
  'zerodeck/system/cancel': DEFAULT_CALL_TIMEOUT_MS,
  'zerodeck/system/operation': DEFAULT_CALL_TIMEOUT_MS,
  // The server grants explicit longer budgets to these routes; keep the page above them too.
  'zerodeck/system/check': 180_000 + CLIENT_DEADLINE_GRACE_MS,
  'zerodeck/system/plan': 120_000 + CLIENT_DEADLINE_GRACE_MS,
};

interface ActiveAuthRefresh {
  readonly controller: AbortController;
  cancel: () => void;
}

/**
 * Reconnecting WebSocket client for the daemon RPC protocol.
 *
 * Calls are queued while offline and flushed after reconnect. Generation numbers make stale
 * sockets, timers and auth refreshes inert after `stop()`, reconnect or superseding `connect()`.
 */
export class WSRouter implements ConnectionMonitor {
  private runningCalls = new Map<number, PendingCall<unknown>>();
  private eventListeners = new Map<string, Set<(...args: unknown[]) => unknown>>();
  private connectionListeners = new Set<(connected: boolean) => void>();
  private connected = false;
  private authRefresh?: ActiveAuthRefresh;
  private ws?: WebSocketLike;
  private connection?: ConnectionAttempt;
  private reconnectTimer?: ReconnectTimer;
  private reconnectTimerSeq = 0;
  private generation = 0;
  private started = false;
  private reqId = 0;
  private readonly baseUrl: string;
  private readonly reconnectDelayMs: number;
  private readonly maxReconnectDelayMs: number;
  private readonly reconnectJitterRatio: number;
  private readonly random: () => number;
  private readonly schedule: (callback: () => void, delayMs: number) => (() => void) | undefined;
  private reconnectAttempts = 0;
  private stopped = false;
  private lastAuth: string | AuthInfo = '';
  private readonly createSocket: (url: string) => WebSocketLike;
  private readonly refreshAuthToken?: (signal: AbortSignal) => Promise<string | AuthInfo>;
  private readonly authTimeoutMs: number;
  private readonly handshakeTimeoutMs: number;
  private readonly callTimeoutMs: number;
  private readonly routeTimeoutsMs: Record<string, number>;
  private readonly maxPendingCalls: number;
  private readonly onOpen?: () => void;
  readonly sessionId: string;

  constructor(options: WSRouterOptions = {}) {
    this.sessionId = options.sessionId ?? crypto.randomUUID();
    this.baseUrl = options.baseUrl ?? 'ws://127.0.0.1:1337';
    this.reconnectDelayMs = options.reconnectDelayMs ?? 1000;
    this.maxReconnectDelayMs = options.maxReconnectDelayMs ?? 30_000;
    const rawRatio = options.reconnectJitterRatio ?? DEFAULT_RECONNECT_JITTER_RATIO;
    this.reconnectJitterRatio = Math.min(1, Math.max(0, rawRatio));
    this.random = options.random ?? Math.random;
    this.schedule =
      options.schedule ??
      ((callback, delayMs) => {
        const timer = setTimeout(callback, delayMs);
        return () => {
          clearTimeout(timer);
        };
      });
    this.createSocket =
      options.createSocket ?? ((url: string) => new WebSocket(url) as unknown as WebSocketLike);
    this.refreshAuthToken = options.refreshAuthToken;
    this.authTimeoutMs = options.authTimeoutMs ?? DEFAULT_AUTH_TIMEOUT_MS;
    this.handshakeTimeoutMs = options.handshakeTimeoutMs ?? DEFAULT_HANDSHAKE_TIMEOUT_MS;
    this.callTimeoutMs = options.callTimeoutMs ?? DEFAULT_CALL_TIMEOUT_MS;
    this.routeTimeoutsMs = {
      ...DEFAULT_ROUTE_TIMEOUTS_MS,
      ...options.routeTimeoutsMs,
    };
    this.maxPendingCalls = options.maxPendingCalls ?? DEFAULT_MAX_PENDING_CALLS;
    this.onOpen = options.onOpen;
  }

  /** Whether the router currently has an opened, active WebSocket connection. */
  isConnected(): boolean {
    return this.connected;
  }

  /**
   * Subscribes to real connection state transitions. The listener is called only when the boolean
   * changes (open, close, superseding connect or stop), never for repeated socket events.
   */
  subscribeConnection(listener: (connected: boolean) => void): () => void {
    this.connectionListeners.add(listener);
    return () => {
      this.connectionListeners.delete(listener);
    };
  }

  private setConnected(connected: boolean): void {
    if (this.connected === connected) return;
    this.connected = connected;
    for (const listener of [...this.connectionListeners]) {
      try {
        listener(connected);
      } catch (err: unknown) {
        console.error('[ZeroDeck] error in connection listener', err);
      }
    }
  }

  /**
   * Fetches a token and connects, retrying with backoff while the daemon is unreachable (e.g. when
   * Steam's UI loads before `zerodeckd` is listening). Requires `refreshAuthToken`.
   */
  start(): void {
    if (!this.refreshAuthToken) {
      throw new Error('WSRouter.start() requires the refreshAuthToken option');
    }
    if (this.started) return;
    this.stopped = false;
    this.started = true;
    this.generation += 1;
    const generation = this.generation;
    void this.reconnect('', generation);
  }

  /**
   * Permanently closes this router: queues no reconnects, rejects pending calls and removes event
   * listeners. Used when a CEF retry replaces the loader instance on the same page.
   */
  stop(): void {
    this.stopped = true;
    this.started = false;
    this.generation += 1;
    this.cancelReconnectTimer();
    const authRefresh = this.authRefresh;
    this.authRefresh = undefined;
    if (authRefresh) {
      authRefresh.cancel();
      authRefresh.controller.abort();
    }
    this.setConnected(false);
    const connection = this.connection;
    this.connection = undefined;
    this.ws = undefined;
    if (connection) {
      this.clearHandshakeTimer(connection);
      if (!connection.settled) {
        connection.settled = true;
        connection.reject(new Error('WebSocket router stopped'));
      }
      try {
        connection.socket.close?.();
      } catch {
        // A socket that is already closing must not block teardown.
      }
    }
    for (const id of [...this.runningCalls.keys()]) {
      this.settle(id)?.reject(new Error('WebSocket router stopped'));
    }
    this.eventListeners.clear();
  }

  /**
   * Opens one connection with the given auth token and optional at-most-once replay capability.
   * A superseding connect rejects the previous attempt; failure schedules a reconnect unless the
   * router was stopped or the generation changed.
   */
  connect(authToken: string, replayCapable = false): Promise<void> {
    if (this.stopped) {
      return Promise.resolve();
    }
    this.lastAuth = replayCapable
      ? { token: authToken, capabilities: [FULL_SYNC_AT_MOST_ONCE] }
      : authToken;
    this.cancelReconnectTimer();
    this.generation += 1;
    const generation = this.generation;

    const previous = this.connection;
    if (previous) {
      this.connection = undefined;
      this.ws = undefined;
      this.setConnected(false);
      this.clearHandshakeTimer(previous);
      if (!previous.settled) {
        previous.settled = true;
        previous.reject(new Error('WebSocket connection superseded'));
      }
      try {
        previous.socket.close?.();
      } catch {
        // Closing a superseded socket is best effort.
      }
    }

    const url = `${this.baseUrl}/ws?auth=${encodeURIComponent(authToken)}&session=${encodeURIComponent(this.sessionId)}`;
    return new Promise<void>((resolve, reject) => {
      let socket: WebSocketLike;
      try {
        socket = this.createSocket(url);
      } catch (err: unknown) {
        reject(errorFromUnknown(err, 'WebSocket socket creation failed'));
        if (generation === this.generation && !this.stopped) {
          this.scheduleReconnect();
        }
        return;
      }

      const attempt: ConnectionAttempt = {
        socket,
        generation,
        opened: false,
        settled: false,
        resolve,
        reject,
      };
      this.connection = attempt;
      this.ws = socket;
      try {
        this.attachSocketListeners(attempt, replayCapable);
      } catch (err: unknown) {
        this.failConnection(
          attempt,
          errorFromUnknown(err, 'WebSocket listener setup failed'),
          true,
          true,
        );
        return;
      }

      if (this.handshakeTimeoutMs > 0) {
        attempt.handshakeTimer = setTimeout(() => {
          attempt.handshakeTimer = undefined;
          if (attempt.opened || attempt.settled) return;
          if (this.connection !== attempt || this.stopped) return;
          this.failConnection(
            attempt,
            new Error(`WebSocket handshake timed out after ${this.handshakeTimeoutMs}ms`),
            true,
            true,
          );
        }, this.handshakeTimeoutMs);
        (attempt.handshakeTimer as unknown as { unref?: () => void }).unref?.();
      }
    });
  }

  private attachSocketListeners(attempt: ConnectionAttempt, replayCapable: boolean): void {
    const { socket } = attempt;
    socket.addEventListener('open', () => {
      this.handleSocketOpen(attempt, replayCapable);
    });
    socket.addEventListener('message', (rawEvent) => {
      if (this.connection !== attempt || this.ws !== socket) return;
      const msgEvent = rawEvent as { data?: string };
      if (typeof msgEvent.data === 'string') {
        this.handleRawMessage(msgEvent.data);
      }
    });
    socket.addEventListener('close', () => {
      if (this.connection !== attempt || this.ws !== socket) return;
      this.failConnection(
        attempt,
        new Error('WebSocket connection closed before it opened'),
        false,
        true,
      );
    });
    socket.addEventListener('error', (rawEvent) => {
      if (this.connection !== attempt || this.ws !== socket) return;
      this.failConnection(attempt, connectionErrorFromEvent(rawEvent), true, true);
    });
  }

  private handleSocketOpen(attempt: ConnectionAttempt, replayCapable: boolean): void {
    const { socket } = attempt;
    if (this.connection !== attempt || this.ws !== socket || this.stopped) return;
    if (attempt.opened) return;
    attempt.opened = true;
    this.clearHandshakeTimer(attempt);
    this.reconnectAttempts = 0;

    const sent = Array.from(this.runningCalls.values()).filter((pending) => pending.sent);
    if (!replayCapable) {
      // The daemon cannot distinguish a replay from a new request, so resending a call that
      // may have been applied would break at-most-once semantics.
      for (const pending of sent) {
        this.settle(pending.message.id)?.reject(
          new IndeterminateOutcomeError(
            `Call ${pending.message.route} (#${pending.message.id}) was sent before the ` +
              'connection dropped and the daemon cannot confirm its outcome; it may already ' +
              'have been applied. Refresh state before retrying.',
          ),
        );
      }
    }

    const sync: FullSyncMessage = {
      type: MessageType.FullSync,
      messages: replayCapable ? sent.map((pending) => pending.message) : [],
    };
    if (!this.write(sync)) {
      this.failConnection(
        attempt,
        new Error('WebSocket connection failed while sending FULL_SYNC'),
        true,
        true,
      );
      return;
    }

    // Calls created while the socket was down were never sent, so they are ordinary requests.
    for (const pending of Array.from(this.runningCalls.values())) {
      if (this.connection !== attempt || this.ws !== socket || this.stopped) return;
      if (pending.sent) continue;
      if (!this.write(pending.message)) {
        this.failConnection(
          attempt,
          new Error('WebSocket connection failed while flushing pending calls'),
          true,
          true,
        );
        return;
      }
      pending.sent = true;
    }
    if (this.connection !== attempt || this.ws !== socket || this.stopped) return;
    if (attempt.settled) return;

    try {
      this.onOpen?.();
    } catch (err: unknown) {
      console.error('[ZeroDeck] error in onOpen handler', err);
    }
    if (attempt.settled || this.connection !== attempt || this.ws !== socket || this.stopped) {
      return;
    }
    this.setConnected(true);
    attempt.settled = true;
    attempt.resolve();
  }

  private clearHandshakeTimer(attempt: ConnectionAttempt): void {
    if (attempt.handshakeTimer !== undefined) {
      clearTimeout(attempt.handshakeTimer);
      attempt.handshakeTimer = undefined;
    }
  }

  private failConnection(
    attempt: ConnectionAttempt,
    error: Error,
    closeSocket: boolean,
    scheduleReconnect: boolean,
  ): void {
    if (this.connection !== attempt) return;
    this.connection = undefined;
    if (this.ws === attempt.socket) this.ws = undefined;
    this.setConnected(false);
    this.clearHandshakeTimer(attempt);
    if (!attempt.settled) {
      attempt.settled = true;
      attempt.reject(error);
    }
    if (closeSocket) {
      try {
        attempt.socket.close?.();
      } catch {
        // A socket that is already closing must not block reconnecting.
      }
    }
    if (scheduleReconnect && !this.stopped && attempt.generation === this.generation) {
      this.scheduleReconnect();
    }
  }

  private cancelReconnectTimer(): void {
    const timer = this.reconnectTimer;
    if (!timer) return;
    this.reconnectTimer = undefined;
    timer.active = false;
    const cancel = timer.cancel;
    timer.cancel = undefined;
    if (cancel) {
      try {
        cancel();
      } catch {
        // A timer that cannot be cancelled is still ignored through its generation check.
      }
    }
  }

  private scheduleReconnect(): void {
    if (this.stopped || this.reconnectTimer) return;
    const baseDelayMs = Math.min(
      this.reconnectDelayMs * 2 ** this.reconnectAttempts,
      this.maxReconnectDelayMs,
    );
    const factor =
      this.reconnectJitterRatio > 0 ? 1 + (this.random() * 2 - 1) * this.reconnectJitterRatio : 1;
    const delayMs = Math.max(0, Math.round(baseDelayMs * factor));
    this.reconnectAttempts += 1;
    const generation = this.generation;
    const timer: ReconnectTimer = {
      id: ++this.reconnectTimerSeq,
      generation,
      active: true,
    };
    this.reconnectTimer = timer;
    let cancel: (() => void) | undefined;
    try {
      cancel = this.schedule(() => {
        if (!timer.active || this.reconnectTimer !== timer) return;
        timer.active = false;
        this.reconnectTimer = undefined;
        if (this.stopped || generation !== this.generation) return;
        void this.reconnect(this.lastAuth, generation);
      }, delayMs);
    } catch (err: unknown) {
      if (this.reconnectTimer === timer) {
        timer.active = false;
        this.reconnectTimer = undefined;
      }
      console.error('[ZeroDeck] failed to schedule reconnect', err);
      return;
    }
    if (typeof cancel === 'function' && timer.active && this.reconnectTimer === timer) {
      timer.cancel = cancel;
    }
  }

  /**
   * Runs one auth token refresh with a bounded deadline. A timeout aborts the injected signal and
   * rejects so the caller can schedule the next backoff retry; stop() cancels it immediately and
   * no late token can reach connect() for an obsolete generation.
   */
  private async refreshAuthTokenWithTimeout(): Promise<string | AuthInfo> {
    const refresh = this.refreshAuthToken;
    if (!refresh) throw new Error('WSRouter.start() requires the refreshAuthToken option');
    const controller = new AbortController();
    let cancel: (error: Error) => void = () => {};
    const cancelled = new Promise<never>((_resolve, reject) => {
      cancel = reject;
    });
    const active: ActiveAuthRefresh = {
      controller,
      cancel: () => cancel(new Error('WebSocket router stopped')),
    };
    this.authRefresh = active;
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      let timeout: Promise<never> = new Promise<never>(() => {});
      if (this.authTimeoutMs > 0) {
        timeout = new Promise<never>((_resolve, reject) => {
          timer = setTimeout(() => {
            timer = undefined;
            controller.abort();
            const error = new Error(
              `WebSocket auth token refresh timed out after ${this.authTimeoutMs}ms`,
            );
            error.name = 'AuthTokenTimeoutError';
            reject(error);
          }, this.authTimeoutMs);
          (timer as unknown as { unref?: () => void }).unref?.();
        });
      }
      let token: Promise<string | AuthInfo>;
      try {
        token = Promise.resolve(refresh(controller.signal));
      } catch (err: unknown) {
        token = Promise.reject(err);
      }
      return await Promise.race([token, timeout, cancelled]);
    } finally {
      if (timer !== undefined) clearTimeout(timer);
      if (this.authRefresh === active) this.authRefresh = undefined;
    }
  }

  private async reconnect(lastAuth: string | AuthInfo, generation: number): Promise<void> {
    if (this.stopped || generation !== this.generation) return;
    let auth = lastAuth;
    if (this.refreshAuthToken) {
      try {
        auth = await this.refreshAuthTokenWithTimeout();
      } catch (err: unknown) {
        if (this.stopped || generation !== this.generation) return;
        console.warn('[ZeroDeck] failed to refresh auth token, retrying', err);
        this.scheduleReconnect();
        return;
      }
    }
    if (this.stopped || generation !== this.generation) return;
    const info = typeof auth === 'string' ? parseAuthResponse(auth, null) : auth;
    try {
      await this.connect(info.token, info.capabilities.includes(FULL_SYNC_AT_MOST_ONCE));
    } catch {
      // connect() already schedules reconnects for socket failures; avoid unhandled rejections.
      if (!this.stopped && !this.connection && !this.reconnectTimer) {
        this.scheduleReconnect();
      }
    }
  }

  private timeoutForRoute(route: string): number | undefined {
    const raw = Object.hasOwn(this.routeTimeoutsMs, route)
      ? (this.routeTimeoutsMs[route] ?? this.callTimeoutMs)
      : this.callTimeoutMs;
    return raw > 0 ? raw : undefined;
  }

  /**
   * Queues or sends one RPC call and returns its result.
   *
   * Rejects when the router is stopped, the pending-call limit is reached, arguments cannot be
   * serialized, the call times out, or the connection drops after a send without replay support
   * (in which case the outcome is indeterminate and callers must reconcile before retrying).
   */
  call<Args extends unknown[] = [], Return = void>(route: string, ...args: Args): Promise<Return> {
    // A stopped router belongs to a CEF attempt that was replaced. Never queue work for it: a
    // pending call would hang forever instead of letting the caller abort its teardown path.
    if (this.stopped) {
      return Promise.reject(new Error('WebSocket router stopped'));
    }
    if (this.maxPendingCalls > 0 && this.runningCalls.size >= this.maxPendingCalls) {
      return Promise.reject(
        new Error(`Too many pending WebSocket calls (limit ${this.maxPendingCalls})`),
      );
    }
    let argsSnapshot: unknown[];
    try {
      argsSnapshot = snapshotCallArgs(route, args);
    } catch (err: unknown) {
      return Promise.reject(err);
    }
    const id = ++this.reqId;
    const message: CallMessage = {
      type: MessageType.Call,
      route,
      args: argsSnapshot,
      id,
    };

    const timeoutMs = this.timeoutForRoute(route);
    return new Promise<Return>((resolve, reject) => {
      const pending: PendingCall<unknown> = {
        resolve: resolve as (value: unknown) => void,
        reject,
        message,
        sent: false,
      };
      if (timeoutMs !== undefined) {
        pending.timer = setTimeout(() => {
          const removed = this.settle(id);
          if (!removed) return;
          if (removed.sent) {
            reject(
              new IndeterminateOutcomeError(
                `Call ${route} (#${id}) timed out after ${timeoutMs}ms after it was sent; its ` +
                  'outcome is indeterminate. Refresh state before retrying.',
              ),
            );
          } else {
            reject(
              new LocalCallTimeoutError(
                `Call ${route} (#${id}) timed out after ${timeoutMs}ms before it was sent`,
              ),
            );
          }
        }, timeoutMs);
        (pending.timer as unknown as { unref?: () => void }).unref?.();
      }
      this.runningCalls.set(id, pending);
      try {
        pending.sent = this.write(message);
      } catch (err: unknown) {
        this.settle(id);
        reject(
          err instanceof Error
            ? err
            : new TypeError(`Call ${route} (#${id}) could not be serialized`),
        );
      }
    });
  }

  /** Returns a bound function that calls {@link call} for a fixed route. */
  callable<Args extends unknown[] = [], Return = void>(
    route: string,
  ): (...args: Args) => Promise<Return> {
    return (...args: Args) => this.call<Args, Return>(route, ...args);
  }

  /** Subscribes to daemon-pushed events; returns the listener for symmetry with removal. */
  addEventListener(event: string, listener: (...args: unknown[]) => unknown) {
    let set = this.eventListeners.get(event);
    if (!set) {
      set = new Set();
      this.eventListeners.set(event, set);
    }
    set.add(listener);
    return listener;
  }

  /** Removes a previously registered event listener and drops empty listener sets. */
  removeEventListener(event: string, listener: (...args: unknown[]) => unknown): void {
    const set = this.eventListeners.get(event);
    if (!set) return;
    set.delete(listener);
    if (set.size === 0) {
      this.eventListeners.delete(event);
    }
  }

  /** Removes a pending call and cancels its timeout, returning it if it was still pending. */
  private settle(id: number): PendingCall<unknown> | undefined {
    const pending = this.runningCalls.get(id);
    if (pending) {
      clearTimeout(pending.timer);
      this.runningCalls.delete(id);
    }
    return pending;
  }

  private handleRawMessage(raw: string): void {
    const data = parseServerMessage(raw);
    if (data === null) {
      // Never include the frame: payloads can carry plugin data or credentials. A malformed or
      // future frame leaves pending calls pending instead of settling them with a wrong value.
      console.warn('[ZeroDeck] ignored an invalid or unknown WebSocket frame');
      return;
    }
    switch (data.type) {
      case MessageType.Reply: {
        this.settle(data.id)?.resolve(data.result);
        this.write({ type: MessageType.ReceivedResponse, id: data.id });
        break;
      }
      case MessageType.Error: {
        const error =
          data.error.name === 'IndeterminateCallOutcome'
            ? new IndeterminateOutcomeError(data.error.error)
            : new PyError(data.error.name, data.error.error, data.error.traceback);
        this.settle(data.id)?.reject(error);
        this.write({ type: MessageType.ReceivedResponse, id: data.id });
        break;
      }
      case MessageType.Discard: {
        this.settle(data.id)?.reject(new Error(`Call ${data.id} discarded by backend`));
        this.write({ type: MessageType.ReceivedResponse, id: data.id });
        break;
      }
      case MessageType.Event: {
        const listeners = this.eventListeners.get(data.event);
        if (!listeners) return;
        const event = data.event;
        const report = (err: unknown) => {
          console.error(`[ZeroDeck] error in event listener ${event}`, err);
        };
        for (const listener of listeners) {
          try {
            void Promise.resolve(listener(...data.args)).catch(report);
          } catch (err: unknown) {
            report(err);
          }
        }
        break;
      }
    }
  }

  /** Writes a frame when the socket is open and returns whether it was handed to the socket. */
  private write(payload: MessageToBackend): boolean {
    if (this.ws?.readyState !== WS_OPEN) {
      return false;
    }
    let encoded: string | undefined;
    try {
      encoded = JSON.stringify(payload);
    } catch {
      return false;
    }
    if (typeof encoded !== 'string') return false;
    try {
      this.ws.send(encoded);
      return true;
    } catch {
      return false;
    }
  }
}
