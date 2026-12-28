/**
 * Single state authority for QAM system status, polling, mutations and reconciliation.
 *
 * Requests carry an epoch that advances on every mutation, disconnect and reconnect, so a late
 * reply cannot overwrite newer state. A mutation with an unknown transport outcome stays pending
 * until reconciliation succeeds; only a fresh snapshot enables further privileged actions.
 */

import { ProtocolValidationError, type SystemApi } from './api.ts';
import {
  describeSystemError,
  describeSystemErrorString,
  extractAuthorizationCommand,
  installedGenerationKey,
  isActiveOperation,
  isAdminAvailable,
  isAdminCancelResult,
  isAdminCheckResult,
  isAdminOperationShape,
  isAdminPlanShape,
  isAuthorizationRequiredError,
  isCurrentPlanValid,
  isIndeterminateOperationError,
  isSystemStatusCompatible,
  planMatchesInstalled,
  snapshotOf,
} from './state.ts';
import type {
  AdminAction,
  AdminOperation,
  AdminPlan,
  IndeterminateIntent,
  IndeterminateMutation,
  ReleaseTarget,
  SystemControllerState,
  SystemRemoteState,
  SystemSnapshot,
  SystemStatus,
} from './types.ts';

/** Operations serialized by the controller that may advance the request epoch. */
export type SystemMutation = 'check' | 'plan' | 'authorize' | 'apply' | 'cancel' | 'reconcile';

/** Dependencies, clock and initial connectivity for one controller instance. */
export interface SystemControllerOptions {
  api: Pick<
    SystemApi,
    'status' | 'check' | 'plan' | 'authorize' | 'apply' | 'operation' | 'cancel'
  >;
  /** Injectable clock in milliseconds for plan expiry tests. */
  now?: () => number;
  initialConnected?: boolean;
}

interface ActiveRefresh {
  seq: number;
  promise: Promise<void>;
}

/**
 * The single authority for QAM system status, polling, mutations and reconciliation.
 *
 * Every request carries the controller's epoch. Any mutation, disconnect or reconnect advances the
 * epoch, so a late status reply can never overwrite a newer plan or operation.
 */
export class SystemController {
  private readonly api: SystemControllerOptions['api'];
  private readonly now: () => number;
  private readonly listeners = new Set<(state: SystemControllerState) => void>();
  private remote: SystemRemoteState = { kind: 'loading' };
  private error: SystemControllerState['error'] = null;
  private mutation: SystemMutation | null = null;
  private connected: boolean;
  private epoch = 0;
  private refreshSeq = 0;
  private activeRefresh: ActiveRefresh | null = null;
  private reconcileInFlight: Promise<void> | null = null;
  /** Serialized network read: polling and reconnect reconciliation never overlap. */
  private readInFlight: Promise<void> | null = null;
  private reconcileAfterMutation = false;
  private postMutationReconcile: Promise<void> | null = null;
  private pendingIntent: IndeterminateIntent | null = null;
  private pendingReason: string | null = null;
  private pendingResolutionInvalid = false;
  private resolvePostMutationReconcile: (() => void) | null = null;
  private disposed = false;
  private state: SystemControllerState;

  constructor(options: SystemControllerOptions) {
    this.api = options.api;
    this.now = options.now ?? (() => Date.now());
    this.connected = options.initialConnected ?? true;
    this.state = this.buildState();
  }

  getState(): SystemControllerState {
    return this.state;
  }

  clearError(): void {
    if (this.disposed || this.error === null) return;
    this.error = null;
    this.emit();
  }

  subscribe(listener: (state: SystemControllerState) => void): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  /** Marks the router connection as lost, preserving the last snapshot for display only. */
  disconnect(reason = 'connection lost'): void {
    if (this.disposed) return;
    const wasConnected = this.connected;
    this.connected = false;
    this.epoch += 1;
    this.activeRefresh = null;
    this.reconcileInFlight = null;
    if (!wasConnected && this.remote.kind === 'disconnected') return;
    const previous = snapshotOf(this.remote);
    // A pending intent lives outside the remote state and survives disconnects.
    this.setRemote({ kind: 'disconnected', snapshot: previous, reason });
  }

  /** Updates connection state from an external connection monitor. */
  setConnected(connected: boolean, reason = 'connection lost'): Promise<void> {
    if (!connected) {
      this.disconnect(reason);
      return Promise.resolve();
    }
    if (this.connected) return Promise.resolve();
    this.connected = true;
    if (this.mutation !== null) return this.scheduleReconcileAfterMutation();
    return this.reconcile();
  }

  /**
   * Reconciles once after a reconnect. Concurrent calls share one in-flight reconciliation, so a
   * burst of reconnect notifications cannot stack status or operation reads.
   */
  reconnect(): Promise<void> {
    if (this.disposed) return Promise.resolve();
    this.connected = true;
    if (this.mutation !== null) return this.scheduleReconcileAfterMutation();
    if (this.reconcileInFlight) return this.reconcileInFlight;
    return this.reconcile();
  }

  /** Explicit reconciliation after reconnect/stale/indeterminate, still requiring a connection. */
  reconcile(): Promise<void> {
    if (this.disposed || !this.connected) return Promise.resolve();
    if (this.mutation !== null) return Promise.resolve();
    if (this.reconcileInFlight) return this.reconcileInFlight;
    // Invalidate a poll started before the reconnect so only this reconciliation may advance state.
    this.epoch += 1;
    this.refreshSeq += 1;
    this.activeRefresh = null;
    const promise = this.runRead().finally(() => {
      if (this.reconcileInFlight === promise) {
        this.reconcileInFlight = null;
        this.emit();
      }
    });
    this.reconcileInFlight = promise;
    this.emit();
    return promise;
  }

  /**
   * Polls status through the single authority. Requires a connection, does not overlap a
   * reconciliation (it reuses the in-flight reconcile), and skips while a mutation is in flight.
   */
  refresh(): Promise<void> {
    if (this.disposed || !this.connected || this.mutation !== null) return Promise.resolve();
    if (this.reconcileInFlight) return this.reconcileInFlight;
    if (this.activeRefresh) return this.activeRefresh.promise;
    const seq = ++this.refreshSeq;
    const promise = this.runRead().finally(() => {
      if (this.activeRefresh?.seq === seq) {
        this.activeRefresh = null;
      }
    });
    this.activeRefresh = { seq, promise };
    return promise;
  }

  /**
   * Serializes every status read behind the previous in-flight read. A poll invalidated by a
   * reconnect may still be on the wire; the reconciliation waits for it to settle before it
   * issues its own read, and the old reply is discarded by its stale epoch.
   */
  private runRead(): Promise<void> {
    const requestedEpoch = this.epoch;
    const previous = this.readInFlight;
    let tracked: Promise<void>;
    const task = (async () => {
      if (previous) {
        try {
          await previous;
        } catch {
          // The previous read reports through state; this read still needs to run.
        }
      }
      if (
        this.disposed ||
        !this.connected ||
        this.mutation !== null ||
        this.epoch !== requestedEpoch
      ) {
        return;
      }
      await this.performReconcile(requestedEpoch);
    })();
    tracked = task.finally(() => {
      if (this.readInFlight === tracked) this.readInFlight = null;
    });
    this.readInFlight = tracked;
    return tracked;
  }

  /** Runs the signed update check. Requires a fresh, compatible admin contract. */
  async check(): Promise<void> {
    if (this.disposed || this.mutation !== null) return;
    if (!this.connected) {
      this.blocked('No connection to the daemon');
      return;
    }
    const snapshot = this.freshSnapshot();
    if (!snapshot) {
      this.blocked('System state is not up to date');
      return;
    }
    if (!isAdminAvailable(snapshot.status)) {
      this.blocked('Administrative contract incompatible or unavailable');
      return;
    }
    if (isActiveOperation(snapshot.operation)) {
      this.blocked('An administrative operation is in progress');
      return;
    }
    const intent: IndeterminateIntent = {
      mutation: 'check',
      action: null,
      planId: null,
      operationId: null,
      installedGeneration: installedGenerationKey(snapshot.status),
    };
    const epoch = this.beginMutation('check');
    if (epoch === null) return;
    try {
      const result = await this.api.check();
      if (this.disposed || epoch !== this.epoch) return;
      if (!isAdminCheckResult(result)) {
        this.markIndeterminate(invalidMutationResponse('invalid update check response'), intent);
        return;
      }
      await this.reloadStatusForMutation(epoch, result.operation ?? undefined);
    } catch (err: unknown) {
      this.handleMutationError(err, epoch, intent);
    } finally {
      if (this.mutation === 'check') this.endMutation();
    }
  }

  /** Prepares a plan, then attempts external authorization and apply. */
  async plan(action: AdminAction): Promise<void> {
    if (this.disposed || this.mutation !== null) return;
    if (!this.connected) {
      this.blocked('No connection to the daemon');
      return;
    }
    const snapshot = this.freshSnapshot();
    if (!snapshot) {
      this.blocked('System state is not up to date');
      return;
    }
    if (!isAdminAvailable(snapshot.status)) {
      this.blocked('Administrative contract incompatible or unavailable');
      return;
    }
    if (isActiveOperation(snapshot.operation)) {
      this.blocked('An administrative operation is in progress');
      return;
    }
    if (snapshot.plan !== null) {
      this.blocked('A plan is already pending');
      return;
    }
    const installedGeneration = installedGenerationKey(snapshot.status);
    const intent = this.intentForPlan(action, null, snapshot.status);
    const epoch = this.beginMutation('plan');
    if (epoch === null) return;
    try {
      const plan = await this.api.plan(action);
      if (this.disposed || epoch !== this.epoch) return;
      if (!isAdminPlanShape(plan)) {
        this.markIndeterminate(
          invalidMutationResponse('invalid administrative plan response'),
          intent,
        );
        return;
      }
      const planIntent = this.intentForPlan(action, plan, snapshot.status);
      const current = this.freshSnapshot();
      if (!current) {
        this.markIndeterminate(
          invalidMutationResponse('system state is no longer up to date'),
          planIntent,
        );
        return;
      }
      if (installedGenerationKey(current.status) !== installedGeneration) {
        this.markIndeterminate(
          invalidMutationResponse('installed generation changed while preparing the plan'),
          planIntent,
        );
        return;
      }
      if (!planMatchesInstalled(plan, current.status.installed)) {
        this.markIndeterminate(
          invalidMutationResponse('plan does not match the confirmed installed generation'),
          planIntent,
        );
        return;
      }
      this.setRemote({
        kind: 'fresh',
        snapshot: {
          ...current,
          plan,
          operation: null,
          authorizationCommand: null,
        },
      });
      const authorized = await this.authorizeCurrentPlan(plan, epoch);
      if (!authorized) return;
      await this.applyCurrentPlan(authorized, epoch);
    } catch (err: unknown) {
      this.handleMutationError(err, epoch, intent);
    } finally {
      if (this.mutation === 'plan') this.endMutation();
    }
  }

  /** Authorizes the current plan (or returns the external command when required). */
  async authorize(): Promise<void> {
    if (this.disposed || this.mutation !== null) return;
    if (!this.connected) {
      this.blocked('No connection to the daemon');
      return;
    }
    const snapshot = this.freshSnapshot();
    if (!snapshot) {
      this.blocked('System state is not up to date');
      return;
    }
    if (!isAdminAvailable(snapshot.status)) {
      this.blocked('Administrative contract incompatible or unavailable');
      return;
    }
    if (isActiveOperation(snapshot.operation)) {
      this.blocked('An administrative operation is in progress');
      return;
    }
    const plan = snapshot.plan;
    if (!plan || !isCurrentPlanValid(snapshot, plan, this.now())) {
      this.blocked('Invalid or expired plan');
      return;
    }
    const intent = this.intentForPlanTransition('authorize', plan, snapshot.status);
    const epoch = this.beginMutation('authorize');
    if (epoch === null) return;
    try {
      await this.authorizeCurrentPlan(plan, epoch);
    } catch (err: unknown) {
      this.handleMutationError(err, epoch, intent);
    } finally {
      if (this.mutation === 'authorize') this.endMutation();
    }
  }

  /**
   * Applies the current plan. External authorization is required; if it is not recorded yet the
   * authorize route is called first, which surfaces the exact external command and stops apply.
   */
  async apply(): Promise<void> {
    if (this.disposed || this.mutation !== null) return;
    if (!this.connected) {
      this.blocked('No connection to the daemon');
      return;
    }
    const snapshot = this.freshSnapshot();
    if (!snapshot) {
      this.blocked('System state is not up to date');
      return;
    }
    if (!isAdminAvailable(snapshot.status)) {
      this.blocked('Administrative contract incompatible or unavailable');
      return;
    }
    if (isActiveOperation(snapshot.operation)) {
      this.blocked('An administrative operation is in progress');
      return;
    }
    let plan = snapshot.plan;
    if (!plan || !isCurrentPlanValid(snapshot, plan, this.now())) {
      this.blocked('Invalid or expired plan');
      return;
    }
    const applyIntent = this.intentForPlanTransition('apply', plan, snapshot.status);
    const epoch = this.beginMutation('apply');
    if (epoch === null) return;
    try {
      if (plan.authorized_at == null) {
        const authorized = await this.authorizeCurrentPlan(plan, epoch);
        if (!authorized) return;
        plan = authorized;
      }
      if (plan.authorized_at == null) {
        throw new Error('external authorization not yet recorded');
      }
      await this.applyCurrentPlan(plan, epoch);
    } catch (err: unknown) {
      this.handleMutationError(err, epoch, applyIntent);
    } finally {
      if (this.mutation === 'apply') this.endMutation();
    }
  }

  /** Cancels the current plan. Requires a fresh, reconciled plan identity. */
  async cancel(): Promise<void> {
    if (this.disposed || this.mutation !== null) return;
    if (!this.connected) {
      this.blocked('No connection to the daemon');
      return;
    }
    const snapshot = this.freshSnapshot();
    if (!snapshot) {
      this.blocked('System state is not up to date');
      return;
    }
    if (!isAdminAvailable(snapshot.status)) {
      this.blocked('Administrative contract incompatible or unavailable');
      return;
    }
    if (isActiveOperation(snapshot.operation)) {
      this.blocked('An administrative operation is in progress');
      return;
    }
    const plan = snapshot.plan;
    if (!plan || plan.id.length === 0 || plan.consumed) {
      this.blocked('No valid plan to cancel');
      return;
    }
    const intent = this.intentForPlanTransition('cancel', plan, snapshot.status);
    const epoch = this.beginMutation('cancel');
    if (epoch === null) return;
    try {
      const result = await this.api.cancel(plan.id);
      if (this.disposed || epoch !== this.epoch) return;
      if (!isAdminCancelResult(result)) {
        this.markIndeterminate(invalidMutationResponse('invalid cancellation response'), intent);
        return;
      }
      if (result.cancelled) {
        const current = this.freshSnapshot();
        if (current) {
          this.setRemote({
            kind: 'fresh',
            snapshot: {
              ...current,
              plan: null,
              operation: null,
              authorizationCommand: null,
            },
          });
        }
      }
    } catch (err: unknown) {
      this.handleMutationError(err, epoch, intent);
    } finally {
      if (this.mutation === 'cancel') this.endMutation();
    }
  }

  /** Permanently stops this controller; late responses can no longer advance state. */
  dispose(): void {
    this.disposed = true;
    this.epoch += 1;
    this.refreshSeq += 1;
    this.activeRefresh = null;
    this.reconcileInFlight = null;
    this.reconcileAfterMutation = false;
    this.resolvePostMutationReconcile?.();
    this.resolvePostMutationReconcile = null;
    this.postMutationReconcile = null;
    this.pendingIntent = null;
    this.pendingReason = null;
    this.listeners.clear();
  }

  private async performReconcile(epoch: number): Promise<void> {
    if (this.disposed || !this.connected || this.mutation !== null || epoch !== this.epoch) {
      return;
    }
    try {
      const status = await this.api.status();
      if (this.disposed || !this.connected || this.mutation !== null || epoch !== this.epoch) {
        return;
      }
      if (!isSystemStatusCompatible(status)) {
        this.setRemote({
          kind: 'incompatible',
          reason: 'unsupported schema or capabilities',
          snapshot: snapshotOf(this.remote),
        });
        return;
      }
      if (this.pendingIntent) {
        await this.resolveIndeterminate(status, epoch);
        return;
      }
      this.ingestFreshStatus(status, epoch);
    } catch (err: unknown) {
      if (this.disposed || !this.connected || this.mutation !== null || epoch !== this.epoch) {
        return;
      }
      if (isProtocolValidationError(err)) {
        this.setRemote({
          kind: 'incompatible',
          reason: describeSystemErrorString(err),
          snapshot: snapshotOf(this.remote),
        });
        return;
      }
      if (this.pendingIntent) {
        // Preserve the pending intent across transient read failures.
        return;
      }
      const reason = describeSystemErrorString(err);
      const previous = snapshotOf(this.remote);
      if (previous) {
        this.setRemote({ kind: 'stale', snapshot: previous, reason });
      } else {
        this.setRemote({ kind: 'disconnected', snapshot: null, reason });
      }
    }
  }

  private indeterminateIntent(): IndeterminateIntent | null {
    return this.pendingIntent;
  }

  private async resolveIndeterminate(status: SystemStatus, epoch: number): Promise<void> {
    const intent = this.indeterminateIntent();
    // Without a retained intent there is no evidence that the unknown outcome resolved.
    if (!intent) return;
    const previous = snapshotOf(this.remote);
    this.pendingResolutionInvalid = false;
    let resolved = false;
    switch (intent.mutation) {
      case 'check':
        resolved = this.completeIntent(status, epoch, previous);
        break;
      case 'plan':
        resolved = this.resolvePlanIndeterminate(status, epoch, previous, intent);
        break;
      case 'authorize':
        resolved = this.resolveAuthorizeIndeterminate(status, epoch, previous, intent);
        break;
      case 'apply':
        resolved = await this.resolveApplyIndeterminate(status, epoch, previous, intent);
        break;
      case 'cancel':
        resolved = this.resolveCancelIndeterminate(status, epoch, previous, intent);
        break;
    }
    if (!resolved && epoch === this.epoch && !this.pendingResolutionInvalid) {
      this.retainPendingSnapshot(status, epoch, previous);
    }
  }

  /** Completes the pending intent only when `status` itself is a valid remote snapshot. */
  private completeIntent(
    status: SystemStatus,
    epoch: number,
    previous: SystemSnapshot | null,
    operationOverride?: AdminOperation | null,
  ): boolean {
    if (this.disposed || epoch !== this.epoch) return false;
    if (!isSystemStatusCompatible(status)) {
      this.setRemote({
        kind: 'incompatible',
        reason: 'unsupported schema or capabilities',
        snapshot: previous,
      });
      return false;
    }
    this.pendingIntent = null;
    this.pendingReason = null;
    return this.ingestFreshStatus(status, epoch, previous, operationOverride);
  }

  /** Refreshes the visible snapshot while keeping the unknown intent separate and blocking. */
  private retainPendingSnapshot(
    status: SystemStatus,
    epoch: number,
    previous: SystemSnapshot | null,
  ): void {
    if (this.disposed || epoch !== this.epoch || !this.pendingIntent) return;
    if (!isSystemStatusCompatible(status)) return;
    this.remote = { kind: 'fresh', snapshot: this.buildSnapshot(status, previous) };
    this.emit();
  }

  private resolvePlanIndeterminate(
    status: SystemStatus,
    epoch: number,
    previous: SystemSnapshot | null,
    intent: IndeterminateIntent,
  ): boolean {
    const pending = status.pending_plan ?? null;
    if (pending) {
      if (this.planMatchesPlanIntent(pending, status, intent)) {
        return this.completeIntent(status, epoch, previous);
      }
      // A different plan occupies the slot; preserve the real state without associating it with
      // the old intent. The original plan cannot still arrive once another plan is persisted.
      return this.completeIntent(status, epoch, previous);
    }
    if (isActiveOperation(status.operation)) return false;
    // Absence of a plan with no active operation is the best available terminal evidence; a
    // delayed preparation that appears later is shown by the next reconciliation.
    return this.completeIntent(status, epoch, previous);
  }

  private resolveAuthorizeIndeterminate(
    status: SystemStatus,
    epoch: number,
    previous: SystemSnapshot | null,
    intent: IndeterminateIntent,
  ): boolean {
    // The authorize route is primarily a query: when external approval is absent it returns the
    // exact command rather than performing privileged work. A valid status therefore resolves
    // this intent (authorized plan, same un-authorized plan so the command can be requested
    // again, expired/absent plan, or a matching operation to follow).
    const statusOperation = status.operation ?? null;
    if (statusOperation && this.operationMatchesIntent(statusOperation, intent)) {
      return this.completeIntent(status, epoch, previous, statusOperation);
    }
    return this.completeIntent(status, epoch, previous);
  }

  private resolveCancelIndeterminate(
    status: SystemStatus,
    epoch: number,
    previous: SystemSnapshot | null,
    intent: IndeterminateIntent,
  ): boolean {
    const pending = status.pending_plan ?? null;
    if (pending && (intent.planId === null || pending.id === intent.planId)) {
      return false;
    }
    const statusOperation = status.operation ?? null;
    if (statusOperation && this.operationConflictsWithIntent(statusOperation, intent)) {
      if (isActiveOperation(statusOperation)) return false;
      // A terminal operation for the plan is evidence that the plan was applied instead of
      // cancelled; present that result instead of remaining blocked forever.
      return this.completeIntent(status, epoch, previous, statusOperation);
    }
    return this.completeIntent(status, epoch, previous);
  }

  private async resolveApplyIndeterminate(
    status: SystemStatus,
    epoch: number,
    previous: SystemSnapshot | null,
    intent: IndeterminateIntent,
  ): Promise<boolean> {
    const statusOperation = status.operation ?? null;
    if (statusOperation && this.operationMatchesIntent(statusOperation, intent)) {
      return this.completeIntent(status, epoch, previous, statusOperation);
    }
    const operationId = intent.operationId;
    if (!operationId) return false;
    let operation: AdminOperation | null;
    try {
      operation = await this.api.operation(operationId);
    } catch (err: unknown) {
      if (this.disposed || !this.connected || epoch !== this.epoch) return false;
      if (isProtocolValidationError(err)) {
        this.pendingResolutionInvalid = true;
        this.setRemote({
          kind: 'incompatible',
          reason: describeSystemErrorString(err),
          snapshot: previous,
        });
      }
      // Still unknown: preserve the intent and do not let a later status poll erase it.
      return false;
    }
    if (this.disposed || !this.connected || epoch !== this.epoch) return false;
    if (operation !== null) {
      if (!this.operationMatchesIntent(operation, intent)) return false;
      return this.completeIntent(status, epoch, previous, operation);
    }
    // Do not infer success from an arbitrary generation change, and never discard a different
    // active operation returned by the daemon: retain both the visible status and the pending
    // intent when there is no proof about the original operation.
    return false;
  }

  private planMatchesPlanIntent(
    plan: AdminPlan,
    status: SystemStatus,
    intent: IndeterminateIntent,
  ): boolean {
    if (plan.consumed) return false;
    if (!planMatchesInstalled(plan, status.installed)) return false;
    if (intent.action !== null && !sameAdminAction(plan.action, intent.action)) return false;
    if (intent.planId !== null && plan.id !== intent.planId) return false;
    if (intent.operationId !== null && plan.operation_id !== intent.operationId) return false;
    return true;
  }

  private operationMatchesIntent(operation: AdminOperation, intent: IndeterminateIntent): boolean {
    if (intent.operationId === null && intent.planId === null) return false;
    if (intent.operationId !== null && operation.id !== intent.operationId) return false;
    if (intent.planId !== null && operation.plan_id !== intent.planId) return false;
    return true;
  }

  private operationConflictsWithIntent(
    operation: AdminOperation,
    intent: IndeterminateIntent,
  ): boolean {
    if (intent.operationId !== null && operation.id === intent.operationId) return true;
    if (intent.planId !== null && operation.plan_id === intent.planId) return true;
    return false;
  }

  private ingestFreshStatus(
    status: SystemStatus,
    epoch: number,
    previous: SystemSnapshot | null = snapshotOf(this.remote),
    operationOverride?: AdminOperation | null,
  ): boolean {
    if (this.disposed || epoch !== this.epoch) return false;
    if (!isSystemStatusCompatible(status)) {
      this.setRemote({
        kind: 'incompatible',
        reason: 'unsupported schema or capabilities',
        snapshot: previous,
      });
      return false;
    }
    const snapshot = this.buildSnapshot(status, previous, operationOverride);
    this.setRemote({ kind: 'fresh', snapshot });
    return true;
  }

  private buildSnapshot(
    status: SystemStatus,
    previous: SystemSnapshot | null,
    operationOverride?: AdminOperation | null,
  ): SystemSnapshot {
    const cleanStatus: SystemStatus = { ...status };
    delete cleanStatus.remote;
    let operation =
      operationOverride !== undefined ? operationOverride : (cleanStatus.operation ?? null);
    if (operationOverride === undefined && !cleanStatus.operation) {
      operation = null;
    }
    let plan = cleanStatus.pending_plan ?? null;
    if (plan && !planMatchesInstalled(plan, cleanStatus.installed)) {
      plan = null;
    }
    const previousGeneration = installedGenerationKey(previous?.status);
    const nextGeneration = installedGenerationKey(cleanStatus);
    const generationChanged = previousGeneration !== null && previousGeneration !== nextGeneration;
    let authorizationCommand = previous?.authorizationCommand ?? null;
    if (
      generationChanged ||
      !plan ||
      !previous?.plan ||
      previous.plan.id !== plan.id ||
      plan.authorized_at != null
    ) {
      authorizationCommand = null;
    }
    return {
      status: cleanStatus,
      operation,
      plan,
      authorizationCommand,
    };
  }

  private async reloadStatusForMutation(
    epoch: number,
    operationFallback?: AdminOperation,
  ): Promise<void> {
    try {
      const status = await this.api.status();
      if (this.disposed || epoch !== this.epoch) return;
      if (!isSystemStatusCompatible(status)) {
        this.setRemote({
          kind: 'incompatible',
          reason: 'unsupported schema or capabilities',
          snapshot: snapshotOf(this.remote),
        });
        return;
      }
      const previous = snapshotOf(this.remote);
      const override = status.operation ? undefined : operationFallback;
      this.ingestFreshStatus(status, epoch, previous, override);
    } catch (err: unknown) {
      if (this.disposed || epoch !== this.epoch) return;
      if (isProtocolValidationError(err)) {
        this.setRemote({
          kind: 'incompatible',
          reason: describeSystemErrorString(err),
          snapshot: snapshotOf(this.remote),
        });
        return;
      }
      const reason = describeSystemErrorString(err);
      const previous = snapshotOf(this.remote);
      if (previous) {
        const snapshot =
          operationFallback && !previous.operation
            ? { ...previous, operation: operationFallback }
            : previous;
        this.setRemote({ kind: 'stale', snapshot, reason });
      } else {
        this.setRemote({ kind: 'disconnected', snapshot: null, reason });
      }
    }
  }

  private async authorizeCurrentPlan(plan: AdminPlan, epoch: number): Promise<AdminPlan | null> {
    const snapshot = snapshotOf(this.remote);
    if (this.disposed || epoch !== this.epoch) return null;
    if (
      !snapshot ||
      snapshot.plan?.id !== plan.id ||
      !isCurrentPlanValid(snapshot, plan, this.now())
    ) {
      throw new Error('invalid or expired plan');
    }
    const intent = this.intentForPlanTransition('authorize', plan, snapshot.status);
    try {
      const authorized = await this.api.authorize(plan.id);
      if (this.disposed || epoch !== this.epoch) return null;
      if (
        !isAdminPlanShape(authorized) ||
        authorized.id !== plan.id ||
        authorized.operation_id !== plan.operation_id
      ) {
        this.markIndeterminate(invalidMutationResponse('invalid authorization response'), intent);
        return null;
      }
      const current = snapshotOf(this.remote);
      if (!current) return null;
      this.setRemote({
        kind: 'fresh',
        snapshot: { ...current, plan: authorized, authorizationCommand: null },
      });
      return authorized;
    } catch (err: unknown) {
      if (this.disposed) return null;
      if (isIndeterminateOperationError(err) || isProtocolValidationError(err)) {
        this.markIndeterminate(err, intent);
        return null;
      }
      if (isAuthorizationRequiredError(err)) {
        const command = extractAuthorizationCommand(err);
        if (!command) throw err;
        if (epoch === this.epoch) {
          const current = snapshotOf(this.remote);
          if (current && current.plan?.id === plan.id) {
            this.setRemote({
              kind: 'fresh',
              snapshot: { ...current, authorizationCommand: command },
            });
          }
          this.error = describeSystemError(err);
          this.emit();
        }
        return null;
      }
      throw err;
    }
  }

  private async applyCurrentPlan(plan: AdminPlan, epoch: number): Promise<void> {
    const snapshot = snapshotOf(this.remote);
    if (this.disposed || epoch !== this.epoch) return;
    if (
      !snapshot ||
      snapshot.plan?.id !== plan.id ||
      !isCurrentPlanValid(snapshot, plan, this.now())
    ) {
      throw new Error('invalid or expired plan');
    }
    if (plan.authorized_at == null) {
      throw new Error('external authorization not yet recorded');
    }
    const intent = this.intentForPlanTransition('apply', plan, snapshot.status);
    try {
      const operation = await this.api.apply(plan.id);
      if (this.disposed || epoch !== this.epoch) return;
      if (
        !isAdminOperationShape(operation) ||
        operation.plan_id !== plan.id ||
        operation.id !== plan.operation_id
      ) {
        this.markIndeterminate(invalidMutationResponse('invalid operation response'), intent);
        return;
      }
      const current = snapshotOf(this.remote);
      if (!current) return;
      this.setRemote({
        kind: 'fresh',
        snapshot: {
          ...current,
          operation,
          plan: null,
          authorizationCommand: null,
        },
      });
    } catch (err: unknown) {
      if (this.disposed) return;
      if (isIndeterminateOperationError(err) || isProtocolValidationError(err)) {
        this.markIndeterminate(err, intent);
        return;
      }
      if (isAuthorizationRequiredError(err)) {
        const command = extractAuthorizationCommand(err);
        if (command && epoch === this.epoch) {
          const current = snapshotOf(this.remote);
          if (current && current.plan?.id === plan.id) {
            this.setRemote({
              kind: 'fresh',
              snapshot: { ...current, authorizationCommand: command },
            });
          }
          this.error = describeSystemError(err);
          this.emit();
          return;
        }
      }
      throw err;
    }
  }

  private handleMutationError(err: unknown, epoch: number, intent: IndeterminateIntent): void {
    if (this.disposed) return;
    if (
      isIndeterminateOperationError(err) ||
      isProtocolValidationError(err) ||
      isInvalidMutationResponseError(err)
    ) {
      this.markIndeterminate(err, intent);
      return;
    }
    if (epoch !== this.epoch) return;
    if (isAuthorizationRequiredError(err)) {
      const command = extractAuthorizationCommand(err);
      if (command) {
        const snapshot = snapshotOf(this.remote);
        if (snapshot?.plan) {
          this.setRemote({
            kind: 'fresh',
            snapshot: { ...snapshot, authorizationCommand: command },
          });
        }
        this.error = describeSystemError(err);
        this.emit();
        return;
      }
    }
    this.error = describeSystemError(err);
    this.emit();
  }

  private markIndeterminate(err: unknown, intent: IndeterminateIntent): void {
    if (this.disposed) return;
    const reason = describeSystemErrorString(err);
    this.error = describeSystemError(err);
    this.pendingIntent = intent;
    this.pendingReason = reason;
    this.emit();
  }

  private intentForPlan(
    action: AdminAction,
    plan: AdminPlan | null,
    status: SystemStatus | null,
  ): IndeterminateIntent {
    return {
      mutation: 'plan',
      action,
      planId: plan?.id ?? null,
      operationId: plan?.operation_id ?? null,
      installedGeneration: installedGenerationKey(status),
    };
  }

  private intentForPlanTransition(
    mutation: Exclude<IndeterminateMutation, 'check' | 'plan'>,
    plan: AdminPlan,
    status: SystemStatus | null,
  ): IndeterminateIntent {
    return {
      mutation,
      action: plan.action,
      planId: plan.id,
      operationId: plan.operation_id,
      installedGeneration: installedGenerationKey(status),
    };
  }

  private freshSnapshot(): SystemSnapshot | null {
    if (this.pendingIntent !== null) return null;
    return this.remote.kind === 'fresh' ? this.remote.snapshot : null;
  }

  private beginMutation(kind: SystemMutation): number | null {
    if (this.disposed || this.mutation !== null) return null;
    this.epoch += 1;
    this.refreshSeq += 1;
    this.activeRefresh = null;
    this.error = null;
    this.mutation = kind;
    this.emit();
    return this.epoch;
  }

  private endMutation(): void {
    this.mutation = null;
    this.emit();
    this.flushScheduledReconcile();
  }

  private scheduleReconcileAfterMutation(): Promise<void> {
    this.reconcileAfterMutation = true;
    if (!this.postMutationReconcile) {
      this.postMutationReconcile = new Promise<void>((resolve) => {
        this.resolvePostMutationReconcile = resolve;
      });
    }
    return this.postMutationReconcile;
  }

  private flushScheduledReconcile(): void {
    if (!this.reconcileAfterMutation) return;
    this.reconcileAfterMutation = false;
    const resolve = this.resolvePostMutationReconcile;
    this.resolvePostMutationReconcile = null;
    this.postMutationReconcile = null;
    if (this.disposed || !this.connected) {
      resolve?.();
      return;
    }
    // Any in-flight reconciliation belongs to a pre-mutation epoch and cannot satisfy this one.
    this.reconcileInFlight = null;
    const reconciliation = this.reconcile();
    if (resolve) {
      void reconciliation.then(
        () => resolve(),
        () => resolve(),
      );
    }
  }

  private blocked(message: string): void {
    this.error = { name: 'SystemStateError', message };
    this.emit();
  }

  private setRemote(remote: SystemRemoteState): void {
    this.remote = remote;
    this.emit();
  }

  private presentedRemote(): SystemRemoteState {
    if (this.pendingIntent && (this.remote.kind === 'fresh' || this.remote.kind === 'stale')) {
      const snapshot = snapshotOf(this.remote);
      if (snapshot) {
        return {
          kind: 'indeterminate',
          snapshot,
          reason: this.pendingReason ?? 'unknown result',
          operationId: this.pendingIntent.operationId,
          intent: this.pendingIntent,
        };
      }
    }
    return this.remote;
  }

  private buildState(): SystemControllerState {
    const remote = this.presentedRemote();
    const snapshot = snapshotOf(remote);
    const operationId =
      this.pendingIntent !== null
        ? this.pendingIntent.operationId
        : (snapshot?.operation?.id ?? null);
    return {
      remote,
      pendingIntent: this.pendingIntent,
      pendingReason: this.pendingReason,
      busy: this.mutation !== null,
      mutation: this.mutation,
      error: this.error,
      connected: this.connected,
      epoch: this.epoch,
      planId: snapshot?.plan?.id ?? null,
      operationId,
      phase: snapshot?.operation?.phase ?? null,
      installedGeneration: snapshot ? installedGenerationKey(snapshot.status) : null,
      reconciling: this.reconcileInFlight !== null,
    };
  }

  private emit(): void {
    if (this.disposed) return;
    this.state = this.buildState();
    for (const listener of this.listeners) {
      listener(this.state);
    }
  }
}

function invalidMutationResponse(message: string): Error {
  const error = new Error(message);
  error.name = 'InvalidMutationResponseError';
  return error;
}

function isInvalidMutationResponseError(err: unknown): boolean {
  return err instanceof Error && err.name === 'InvalidMutationResponseError';
}

function isProtocolValidationError(err: unknown): boolean {
  if (err instanceof ProtocolValidationError) return true;
  if (typeof err !== 'object' || err === null) return false;
  const candidate = err as { code?: unknown; name?: unknown };
  return (
    candidate.code === 'ProtocolValidationError' || candidate.name === 'ProtocolValidationError'
  );
}

function sameAdminAction(left: AdminAction, right: AdminAction): boolean {
  if (left.kind !== right.kind) return false;
  switch (left.kind) {
    case 'check_updates':
    case 'upgrade': {
      if (right.kind !== left.kind) return false;
      return (left.channel ?? null) === (right.channel ?? null);
    }
    case 'switch':
      return right.kind === 'switch' && sameReleaseTarget(left.target, right.target);
    case 'rollback':
    case 'uninstall':
      return true;
  }
}

function sameReleaseTarget(left: ReleaseTarget, right: ReleaseTarget): boolean {
  if (left.kind !== right.kind) return false;
  switch (left.kind) {
    case 'stable':
    case 'beta':
      return true;
    case 'exact_version':
      return right.kind === 'exact_version' && left.version === right.version;
    case 'preview':
      return right.kind === 'preview' && left.pr === right.pr && left.full === right.full;
  }
}
