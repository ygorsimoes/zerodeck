/**
 * Wire types for the QAM administration routes.
 *
 * These are intentionally closed unions. The page never sends a command, URL or executable path;
 * the daemon validates the same shape again in Rust.
 */

export type AdminAuthorization = 'polkit' | 'cli-only' | 'unavailable';

export type AdminPhase =
  | 'idle'
  | 'checking'
  | 'downloading'
  | 'verifying'
  | 'applying'
  | 'reconnecting'
  | 'succeeded'
  | 'failed'
  | 'rolled_back';

export type QamSurface = 'none' | 'native' | 'overlay';

export type QamPhase = 'waiting' | 'prepared' | 'ready' | 'degraded' | 'failed';

export interface QamStatus {
  surface: QamSurface;
  phase: QamPhase;
  registered: boolean;
  mounted: boolean;
  visible: boolean;
  reason?: string | null;
}

export type ReleaseTarget =
  | { kind: 'stable' }
  | { kind: 'beta' }
  | { kind: 'exact_version'; version: string }
  | { kind: 'preview'; pr: number; full: boolean };

export type AdminAction =
  | { kind: 'check_updates'; channel?: string | null }
  | { kind: 'upgrade'; channel?: string | null }
  | { kind: 'switch'; target: ReleaseTarget }
  | { kind: 'rollback' }
  | { kind: 'uninstall' };

export interface InstalledIdentity {
  version: string;
  build_id: string;
  channel?: string | null;
  digest?: string | null;
}

export interface PreviewIdentity {
  pr: number;
  commit: string;
  scope: 'managed' | 'full';
}

export interface PlannedTarget {
  version: string;
  channel?: string | null;
  digest?: string | null;
  host_digest?: string | null;
  preview?: PreviewIdentity | null;
}

export interface AdminPlan {
  schema: number;
  id: string;
  operation_id: string;
  action: AdminAction;
  from?: InstalledIdentity | null;
  target?: PlannedTarget | null;
  source_generation?: string | null;
  source_anchor?: string | null;
  authorization: AdminAuthorization;
  created_at: number;
  expires_at: number;
  authorized_at?: number | null;
  consumed: boolean;
}

export interface AdminOperation {
  schema: number;
  id: string;
  plan_id: string;
  action: AdminAction;
  phase: AdminPhase;
  progress?: number | null;
  message?: string | null;
  started_at: number;
  finished_at?: number | null;
  error?: string | null;
}

export interface SystemStatus {
  schema: number;
  installed?: InstalledIdentity | null;
  selected_channel?: string | null;
  available?: PlannedTarget | null;
  rollback_available: boolean;
  pinned: boolean;
  preview?: PreviewIdentity | null;
  operation?: AdminOperation | null;
  pending_plan?: AdminPlan | null;
  qam: QamStatus;
  admin_authorization: AdminAuthorization;
  capabilities: string[];
  /**
   * Client-only projection metadata attached by the QAM before rendering the panel. It is never
   * part of the daemon wire contract and is always absent from snapshots held by the controller.
   */
  remote?: SystemRemoteMeta;
}

export interface AdminCheckResult {
  update: unknown;
  operation?: AdminOperation | null;
}

export const SYSTEM_STATUS_SCHEMA = 1;
export const QAM_STATUS_CAPABILITY = 'qam-status-v2';
export const QAM_ADMIN_CAPABILITY = 'qam-admin-v1';

/** Normalized combination of the fields that describe one administration snapshot. */
export interface SystemSnapshot {
  status: SystemStatus;
  operation: AdminOperation | null;
  plan: AdminPlan | null;
  authorizationCommand: string | null;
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
    };

export interface SystemError {
  name: string;
  message: string;
}

export interface SystemControllerState {
  remote: SystemRemoteState;
  busy: boolean;
  mutation: string | null;
  error: SystemError | null;
  connected: boolean;
  epoch: number;
  planId: string | null;
  operationId: string | null;
  phase: AdminPhase | null;
  installedGeneration: string | null;
  reconciling: boolean;
}

const AUTHORIZATIONS = new Set<AdminAuthorization>(['polkit', 'cli-only', 'unavailable']);
const PHASES = new Set<AdminPhase>([
  'idle',
  'checking',
  'downloading',
  'verifying',
  'applying',
  'reconnecting',
  'succeeded',
  'failed',
  'rolled_back',
]);

function record(value: unknown): Record<string, unknown> | undefined {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return undefined;
  return value as Record<string, unknown>;
}

export function isAdminAuthorization(value: unknown): value is AdminAuthorization {
  return typeof value === 'string' && AUTHORIZATIONS.has(value as AdminAuthorization);
}

export function isAdminPhase(value: unknown): value is AdminPhase {
  return typeof value === 'string' && PHASES.has(value as AdminPhase);
}

export function isReleaseTarget(value: unknown): value is ReleaseTarget {
  const target = record(value);
  if (!target || typeof target.kind !== 'string') return false;
  switch (target.kind) {
    case 'stable':
    case 'beta':
      return true;
    case 'exact_version':
      return typeof target.version === 'string' && target.version.length > 0;
    case 'preview':
      return (
        typeof target.pr === 'number' &&
        Number.isInteger(target.pr) &&
        target.pr > 0 &&
        typeof target.full === 'boolean'
      );
    default:
      return false;
  }
}

export function isAdminAction(value: unknown): value is AdminAction {
  const action = record(value);
  if (!action || typeof action.kind !== 'string') return false;
  switch (action.kind) {
    case 'check_updates':
    case 'upgrade':
      return (
        action.channel === undefined ||
        action.channel === null ||
        typeof action.channel === 'string'
      );
    case 'switch':
      return isReleaseTarget(action.target);
    case 'rollback':
    case 'uninstall':
      return true;
    default:
      return false;
  }
}
