import { IndeterminateOutcomeError } from '../../wsrouter.ts';
import {
  type AdminAuthorization,
  type AdminCheckResult,
  type AdminOperation,
  type AdminPhase,
  type AdminPlan,
  type InstalledIdentity,
  isAdminAuthorization,
  QAM_ADMIN_CAPABILITY,
  QAM_STATUS_CAPABILITY,
  SYSTEM_STATUS_SCHEMA,
  type SystemControllerState,
  type SystemError,
  type SystemRemoteMeta,
  type SystemRemoteState,
  type SystemSnapshot,
  type SystemStatus,
} from './types.ts';

const ACTIVE_PHASES: ReadonlySet<AdminPhase> = new Set<AdminPhase>([
  'checking',
  'downloading',
  'verifying',
  'applying',
  'reconnecting',
]);

const AUTHORIZATION_MARKER = 'administrative authorization is required: ';

export function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** Validates the minimal contract needed before trusting a SystemStatus reply. */
export function isSystemStatusCompatible(value: unknown): value is SystemStatus {
  if (!isRecord(value)) return false;
  if (value.schema !== SYSTEM_STATUS_SCHEMA) return false;
  if (!Array.isArray(value.capabilities)) return false;
  if (!value.capabilities.every((capability) => typeof capability === 'string')) return false;
  if (!value.capabilities.includes(QAM_STATUS_CAPABILITY)) return false;
  if (!isAdminAuthorization(value.admin_authorization)) return false;
  if (typeof value.rollback_available !== 'boolean') return false;
  if (typeof value.pinned !== 'boolean') return false;
  if (!isRecord(value.qam) || typeof value.qam.phase !== 'string') return false;
  return true;
}

export function hasAdminCapability(status: SystemStatus): boolean {
  return status.capabilities.includes(QAM_ADMIN_CAPABILITY);
}

export function isAdminAvailable(status: SystemStatus): boolean {
  return (
    isSystemStatusCompatible(status) &&
    hasAdminCapability(status) &&
    status.admin_authorization !== 'unavailable'
  );
}

export function isActiveOperation(operation: AdminOperation | null | undefined): boolean {
  return Boolean(operation && ACTIVE_PHASES.has(operation.phase));
}

export function isPlanUnexpired(plan: AdminPlan | null | undefined, nowMs: number): boolean {
  if (!plan || typeof plan.id !== 'string' || plan.id.length === 0) return false;
  if (typeof plan.expires_at !== 'number' || !Number.isFinite(plan.expires_at)) return false;
  if (!Number.isFinite(nowMs)) return false;
  const expiresMs = plan.expires_at * 1000;
  if (!Number.isFinite(expiresMs) || Math.abs(expiresMs) > 8.64e15) return false;
  return expiresMs > nowMs;
}

/** A plan is valid only while it is the current snapshot's unconsumed, unexpired plan. */
export function isCurrentPlanValid(
  snapshot: SystemSnapshot | null,
  plan: AdminPlan | null | undefined,
  nowMs: number,
): boolean {
  if (!snapshot || !plan) return false;
  if (!snapshot.plan || snapshot.plan.id !== plan.id) return false;
  if (plan.consumed) return false;
  if (plan.schema !== SYSTEM_STATUS_SCHEMA) return false;
  return isPlanUnexpired(plan, nowMs);
}

export function installedGenerationKey(status: SystemStatus | null | undefined): string | null {
  if (!status?.installed) return null;
  const installed = status.installed;
  return `${installed.version}\u0000${installed.build_id}\u0000${installed.digest ?? ''}\u0000${installed.channel ?? ''}`;
}

export function sameInstalledIdentity(
  left: InstalledIdentity | null | undefined,
  right: InstalledIdentity | null | undefined,
): boolean {
  if (!left || !right) return true;
  if (left.version !== right.version || left.build_id !== right.build_id) return false;
  if (left.digest && right.digest && left.digest !== right.digest) return false;
  return true;
}

export function planMatchesInstalled(
  plan: AdminPlan | null | undefined,
  installed: InstalledIdentity | null | undefined,
): boolean {
  if (!plan?.from || !installed) return true;
  return sameInstalledIdentity(plan.from, installed);
}

export function snapshotOf(state: SystemRemoteState): SystemSnapshot | null {
  switch (state.kind) {
    case 'loading':
      return null;
    case 'incompatible':
    case 'disconnected':
      return state.snapshot;
    case 'fresh':
    case 'stale':
    case 'indeterminate':
      return state.snapshot;
  }
}

export function remoteMeta(state: SystemRemoteState): SystemRemoteMeta {
  switch (state.kind) {
    case 'loading':
      return { kind: 'loading' };
    case 'fresh':
      return { kind: 'fresh' };
    case 'stale':
      return { kind: 'stale', reason: state.reason };
    case 'incompatible':
      return { kind: 'incompatible', reason: state.reason };
    case 'disconnected':
      return { kind: 'disconnected', reason: state.reason };
    case 'indeterminate':
      return { kind: 'indeterminate', reason: state.reason, operationId: state.operationId };
  }
}

/**
 * Projects the single controller state onto the existing QamView/SystemPanel props. The projection
 * is derived only from `remote`; there is no parallel status/operation/plan state.
 */
export interface ProjectedSystemView {
  status: SystemStatus | null;
  operation: AdminOperation | null;
  plan: AdminPlan | null;
  planId: string | null;
  authorizationCommand: string | null;
  busy: boolean;
}

export function projectSystemView(state: SystemControllerState): ProjectedSystemView {
  const snapshot = snapshotOf(state.remote);
  if (!snapshot) {
    return {
      status: null,
      operation: null,
      plan: null,
      planId: null,
      authorizationCommand: null,
      busy: state.busy,
    };
  }
  return {
    status: { ...snapshot.status, remote: remoteMeta(state.remote) },
    operation: snapshot.operation,
    plan: snapshot.plan,
    planId: snapshot.plan?.id ?? null,
    authorizationCommand: snapshot.authorizationCommand,
    busy: state.busy,
  };
}

export interface SystemAccess {
  fresh: boolean;
  connected: boolean;
  compatible: boolean;
  adminCapable: boolean;
  operationActive: boolean;
  planUnexpired: boolean;
  warning: string | null;
  canCheck: boolean;
  canPlan: boolean;
  canAuthorize: boolean;
  /** True only after the plan has external authorization recorded. */
  canApply: boolean;
  /** UI entry point that runs authorize (showing the external command) before apply. */
  canStartApply: boolean;
  canCancel: boolean;
  canReconcile: boolean;
}

export function remoteWarning(state: SystemRemoteState): string | null {
  switch (state.kind) {
    case 'fresh':
      return null;
    case 'loading':
      return 'Carregando estado do sistema…';
    case 'stale':
      return `Estado do sistema desatualizado (${state.reason}). Ações privilegiadas desabilitadas.`;
    case 'disconnected':
      return `Daemon desconectado (${state.reason}). Ações privilegiadas desabilitadas.`;
    case 'incompatible':
      return `Contrato administrativo incompatível (${state.reason}). Ações desabilitadas.`;
    case 'indeterminate':
      return `Resultado da operação indeterminado (${state.reason}). Reconcilie o estado antes de repetir.`;
  }
}

/**
 * Single authorization policy used by both the controller guards and the panel presentation.
 * Only a fresh snapshot can enable a privileged action; each action has its own precondition.
 */
export function systemAccess(
  state: SystemRemoteState,
  busy = false,
  nowMs = Date.now(),
): SystemAccess {
  const snapshot = snapshotOf(state);
  const status = snapshot?.status ?? null;
  const fresh = state.kind === 'fresh' && snapshot !== null;
  const connected = state.kind !== 'disconnected' && state.kind !== 'loading';
  const compatible = status ? isSystemStatusCompatible(status) : false;
  const adminCapable = Boolean(fresh && status && isAdminAvailable(status));
  const operation = snapshot?.operation ?? null;
  const operationActive = isActiveOperation(operation);
  const plan = snapshot?.plan ?? null;
  const planUnexpired = isPlanUnexpired(plan, nowMs);
  const idle = !busy && !operationActive;
  const currentPlanValid = fresh && isCurrentPlanValid(snapshot, plan, nowMs);
  const warning = remoteWarning(state);
  return {
    fresh,
    connected,
    compatible,
    adminCapable,
    operationActive,
    planUnexpired,
    warning,
    canCheck: fresh && compatible && adminCapable && idle,
    canPlan: fresh && compatible && adminCapable && idle && plan === null,
    canAuthorize: fresh && adminCapable && idle && currentPlanValid,
    canApply: fresh && adminCapable && idle && currentPlanValid && plan?.authorized_at != null,
    canStartApply: fresh && adminCapable && idle && currentPlanValid,
    canCancel:
      fresh && adminCapable && idle && plan !== null && plan.id.length > 0 && !plan.consumed,
    canReconcile:
      state.kind === 'stale' ||
      state.kind === 'disconnected' ||
      state.kind === 'indeterminate' ||
      state.kind === 'incompatible',
  };
}

export function isAuthorizationRequiredError(err: unknown): boolean {
  return err instanceof Error && err.name.includes('AdminAuthorizationRequired');
}

/** Extracts the executable command from the daemon's authorization error, if present. */
export function extractAuthorizationCommand(err: unknown): string | null {
  if (!(err instanceof Error)) return null;
  const index = err.message.indexOf(AUTHORIZATION_MARKER);
  if (index < 0) return null;
  const command = err.message.slice(index + AUTHORIZATION_MARKER.length).trim();
  return command.length > 0 ? command : null;
}

export function describeSystemError(err: unknown): SystemError {
  if (err instanceof Error) {
    return { name: err.name, message: err.message };
  }
  return { name: 'Error', message: String(err) };
}

export function describeSystemErrorString(err: unknown): string {
  return err instanceof Error ? `${err.name}: ${err.message}` : String(err);
}

/**
 * Transport failures whose outcome the daemon cannot confirm. The next mutation must not run until
 * the affected operation has been reconciled.
 */
export function isIndeterminateOperationError(err: unknown): boolean {
  if (err instanceof IndeterminateOutcomeError) return true;
  if (typeof err !== 'object' || err === null) return false;
  const candidate = err as { code?: unknown; name?: unknown };
  if (candidate.code === 'IndeterminateCallOutcome') return true;
  // Legacy cross-realm/serialized errors that cannot preserve the class prototype but keep the
  // exact typed name. Never infer from free-form message text.
  return candidate.name === 'IndeterminateOutcomeError';
}

export function isAdminCheckResult(value: unknown): value is AdminCheckResult {
  return isRecord(value);
}

export function isAdminPlanShape(value: unknown): value is AdminPlan {
  if (!isRecord(value)) return false;
  return (
    value.schema === SYSTEM_STATUS_SCHEMA &&
    typeof value.id === 'string' &&
    value.id.length > 0 &&
    typeof value.operation_id === 'string' &&
    value.operation_id.length > 0
  );
}

export function isAdminOperationShape(value: unknown): value is AdminOperation {
  if (!isRecord(value)) return false;
  return (
    value.schema === SYSTEM_STATUS_SCHEMA &&
    typeof value.id === 'string' &&
    value.id.length > 0 &&
    typeof value.plan_id === 'string' &&
    typeof value.phase === 'string'
  );
}

export function isAuthorization(value: unknown): value is AdminAuthorization {
  return isAdminAuthorization(value);
}
