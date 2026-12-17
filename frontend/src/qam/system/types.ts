/**
 * Wire types for the QAM administration routes, re-exported from the generated Rust protocol
 * bindings.
 *
 * These are intentionally closed unions. The page never sends a command, URL or executable path;
 * the daemon validates the same shape again in Rust. Runtime validation lives in
 * `frontend/src/protocol/validation.ts`.
 */

import type { SystemStatus as WireSystemStatus } from '../../protocol/generated/index.ts';

export type {
  AdminAction,
  AdminAuthorization,
  AdminCancelResult,
  AdminCheckResult,
  AdminOperation,
  AdminPhase,
  AdminPlan,
  AvailableUpdate,
  InstalledIdentity,
  InstalledInfo,
  PlannedTarget,
  PreviewIdentity,
  PreviewScope,
  QamPhase,
  QamStatus,
  QamSurface,
  ReleaseTarget,
  UpdateCheckFailure,
  UpdateCheckReport,
  UpdateOutcome,
  UpdateStatus,
  UpdateStatusNever,
  UpdateStatusReply,
  UpdateStatusUnreadable,
} from '../../protocol/generated/index.ts';

export {
  isAdminAction,
  isAdminAuthorization,
  isAdminPhase,
  isReleaseTarget,
} from '../../protocol/validation.ts';

/**
 * Complete read-only status for the QAM. `remote` is client-only projection metadata attached by
 * the QAM before rendering the panel; it is never part of the daemon wire contract and is always
 * absent from snapshots held by the controller.
 */
export type SystemStatus = WireSystemStatus & {
  remote?: SystemRemoteMeta;
};

export const SYSTEM_STATUS_SCHEMA = 1;
export const QAM_STATUS_CAPABILITY = 'qam-status-v2';
export const QAM_ADMIN_CAPABILITY = 'qam-admin-v1';

/** Normalized combination of the fields that describe one administration snapshot. */
export interface SystemSnapshot {
  status: SystemStatus;
  operation: import('../../protocol/generated/index.ts').AdminOperation | null;
  plan: import('../../protocol/generated/index.ts').AdminPlan | null;
  authorizationCommand: string | null;
}

export type IndeterminateMutation = 'check' | 'plan' | 'authorize' | 'apply' | 'cancel';

/** Original administrative intent retained while a mutation outcome is unknown. */
export interface IndeterminateIntent {
  mutation: IndeterminateMutation;
  action: import('../../protocol/generated/index.ts').AdminAction | null;
  planId: string | null;
  operationId: string | null;
  installedGeneration: string | null;
}

export type SystemRemoteKind =
  'loading' | 'fresh' | 'stale' | 'incompatible' | 'disconnected' | 'indeterminate';

/** Presentation metadata carried on a projected status so the view can describe freshness. */
export interface SystemRemoteMeta {
  kind: SystemRemoteKind;
  reason?: string | null;
  operationId?: string | null;
}

/**
 * Sole source of remote administration state.
 *
 * Only `fresh` enables privileged actions. `stale` and `disconnected` may keep the last good
 * snapshot for display, but never authorize a mutation. `indeterminate` additionally remembers the
 * operation that must be reconciled before another mutation is allowed.
 */
export type SystemRemoteState =
  | { kind: 'loading' }
  | { kind: 'fresh'; snapshot: SystemSnapshot }
  | { kind: 'stale'; snapshot: SystemSnapshot; reason: string }
  | { kind: 'incompatible'; reason: string; snapshot: SystemSnapshot | null }
  | { kind: 'disconnected'; reason: string; snapshot: SystemSnapshot | null }
  | {
      kind: 'indeterminate';
      snapshot: SystemSnapshot;
      reason: string;
      operationId: string | null;
      intent?: IndeterminateIntent | null;
    };

export interface SystemError {
  name: string;
  message: string;
}

export interface SystemControllerState {
  /** Presentation state derived from the remote snapshot; may overlay a pending intent. */
  remote: SystemRemoteState;
  /** Unknown mutation outcome retained independently from connectivity/snapshot validity. */
  pendingIntent: IndeterminateIntent | null;
  pendingReason: string | null;
  busy: boolean;
  mutation: string | null;
  error: SystemError | null;
  connected: boolean;
  epoch: number;
  planId: string | null;
  operationId: string | null;
  phase: import('../../protocol/generated/index.ts').AdminPhase | null;
  installedGeneration: string | null;
  reconciling: boolean;
}
