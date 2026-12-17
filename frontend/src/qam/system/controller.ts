import type { SystemApi } from './api.ts';
import {
  describeSystemError,
  describeSystemErrorString,
  extractAuthorizationCommand,
  installedGenerationKey,
  isActiveOperation,
  isAdminAvailable,
  isAdminCheckResult,
  isAdminOperationShape,
  isAdminPlanShape,
  isAuthorizationRequiredError,
  isCurrentPlanValid,
  isIndeterminateOperationError,
  isRecord,
  isSystemStatusCompatible,
  planMatchesInstalled,
  snapshotOf,
} from './state.ts';
import type {
  AdminAction,
  AdminOperation,
  AdminPlan,
  SystemControllerState,
  SystemRemoteState,
  SystemSnapshot,
  SystemStatus,
} from './types.ts';

export type SystemMutation = 'check' | 'plan' | 'authorize' | 'apply' | 'cancel' | 'reconcile';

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
  disconnect(reason = 'conexão perdida'): void {
    if (this.disposed) return;
    const wasConnected = this.connected;
    this.connected = false;
    this.epoch += 1;
    this.activeRefresh = null;
    this.reconcileInFlight = null;
    if (!wasConnected && this.remote.kind === 'disconnected') return;
    if (this.remote.kind === 'indeterminate') {
      // Keep the indeterminate operation so reconnecting reconciles it instead of erasing it.
      this.emit();
      return;
    }
    const previous = snapshotOf(this.remote);
    this.setRemote({ kind: 'disconnected', snapshot: previous, reason });
  }

  /** Updates connection state from an external connection monitor. */
  setConnected(connected: boolean, reason = 'conexão perdida'): Promise<void> {
    if (!connected) {
      this.disconnect(reason);
      return Promise.resolve();
    }
    if (this.connected) return Promise.resolve();
    this.connected = true;
    return this.reconcile();
  }

  /**
   * Reconciles once after a reconnect. Concurrent calls share one in-flight reconciliation, so a
   * burst of reconnect notifications cannot stack status or operation reads.
   */
  reconnect(): Promise<void> {
    if (this.disposed) return Promise.resolve();
    this.connected = true;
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
      if (this.disposed) return;
      await this.performReconcile();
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
      this.blocked('Sem conexão com o daemon');
      return;
    }
    const snapshot = this.freshSnapshot();
    if (!snapshot) {
      this.blocked('O estado do sistema não está atualizado');
      return;
    }
    if (!isAdminAvailable(snapshot.status)) {
      this.blocked('Contrato administrativo incompatível ou indisponível');
      return;
    }
    if (isActiveOperation(snapshot.operation)) {
      this.blocked('Há uma operação administrativa em andamento');
      return;
    }
    const epoch = this.beginMutation('check');
    if (epoch === null) return;
    try {
      const result = await this.api.check();
      if (this.disposed || epoch !== this.epoch) return;
      if (!isAdminCheckResult(result)) {
        throw new Error('resposta inválida de verificação de atualização');
      }
      await this.reloadStatusForMutation(epoch, result.operation ?? undefined);
    } catch (err: unknown) {
      if (this.disposed) return;
      if (isIndeterminateOperationError(err)) {
        this.markIndeterminate(err, snapshot.plan?.operation_id ?? snapshot.operation?.id ?? null);
        return;
      }
      if (epoch !== this.epoch) return;
      this.error = describeSystemError(err);
      this.emit();
    } finally {
      if (this.mutation === 'check') this.endMutation();
    }
  }

  /** Prepares a plan, then attempts external authorization and apply. */
  async plan(action: AdminAction): Promise<void> {
    if (this.disposed || this.mutation !== null) return;
    if (!this.connected) {
      this.blocked('Sem conexão com o daemon');
      return;
    }
    const snapshot = this.freshSnapshot();
    if (!snapshot) {
      this.blocked('O estado do sistema não está atualizado');
      return;
    }
    if (!isAdminAvailable(snapshot.status)) {
      this.blocked('Contrato administrativo incompatível ou indisponível');
      return;
    }
    if (isActiveOperation(snapshot.operation)) {
      this.blocked('Há uma operação administrativa em andamento');
      return;
    }
    if (snapshot.plan !== null) {
      this.blocked('Já existe um plano pendente');
      return;
    }
    const installedGeneration = installedGenerationKey(snapshot.status);
    const epoch = this.beginMutation('plan');
    if (epoch === null) return;
    try {
      const plan = await this.api.plan(action);
      if (this.disposed || epoch !== this.epoch) return;
      if (!isAdminPlanShape(plan)) {
        this.markIndeterminate(
          invalidMutationResponse('resposta inválida de plano administrativo'),
          planOperationId(snapshot.plan),
        );
        return;
      }
      const current = this.freshSnapshot();
      if (!current) {
        this.markIndeterminate(
          invalidMutationResponse('estado do sistema não está mais atualizado'),
          plan.operation_id,
        );
        return;
      }
      if (installedGenerationKey(current.status) !== installedGeneration) {
        this.markIndeterminate(
          invalidMutationResponse('a geração instalada mudou durante a preparação do plano'),
          plan.operation_id,
        );
        return;
      }
      if (!planMatchesInstalled(plan, current.status.installed)) {
        this.markIndeterminate(
          invalidMutationResponse('o plano não corresponde à geração instalada confirmada'),
          plan.operation_id,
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
      if (this.disposed) return;
      this.handleMutationError(err, epoch, planOperationId(snapshot.plan));
    } finally {
      if (this.mutation === 'plan') this.endMutation();
    }
  }

  /** Authorizes the current plan (or returns the external command when required). */
  async authorize(): Promise<void> {
    if (this.disposed || this.mutation !== null) return;
    if (!this.connected) {
      this.blocked('Sem conexão com o daemon');
      return;
    }
    const snapshot = this.freshSnapshot();
    if (!snapshot) {
      this.blocked('O estado do sistema não está atualizado');
      return;
    }
    if (!isAdminAvailable(snapshot.status)) {
      this.blocked('Contrato administrativo incompatível ou indisponível');
      return;
    }
    if (isActiveOperation(snapshot.operation)) {
      this.blocked('Há uma operação administrativa em andamento');
      return;
    }
    const plan = snapshot.plan;
    if (!plan || !isCurrentPlanValid(snapshot, plan, this.now())) {
      this.blocked('Plano inválido ou expirado');
      return;
    }
    const epoch = this.beginMutation('authorize');
    if (epoch === null) return;
    try {
      await this.authorizeCurrentPlan(plan, epoch);
    } catch (err: unknown) {
      if (this.disposed) return;
      this.handleMutationError(err, epoch, plan.operation_id);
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
      this.blocked('Sem conexão com o daemon');
      return;
    }
    const snapshot = this.freshSnapshot();
    if (!snapshot) {
      this.blocked('O estado do sistema não está atualizado');
      return;
    }
    if (!isAdminAvailable(snapshot.status)) {
      this.blocked('Contrato administrativo incompatível ou indisponível');
      return;
    }
    if (isActiveOperation(snapshot.operation)) {
      this.blocked('Há uma operação administrativa em andamento');
      return;
    }
    let plan = snapshot.plan;
    if (!plan || !isCurrentPlanValid(snapshot, plan, this.now())) {
      this.blocked('Plano inválido ou expirado');
      return;
    }
    const epoch = this.beginMutation('apply');
    if (epoch === null) return;
    try {
      if (plan.authorized_at == null) {
        const authorized = await this.authorizeCurrentPlan(plan, epoch);
        if (!authorized) return;
        plan = authorized;
      }
      if (plan.authorized_at == null) {
        throw new Error('autorização externa ainda não registrada');
      }
      await this.applyCurrentPlan(plan, epoch);
    } catch (err: unknown) {
      if (this.disposed) return;
      this.handleMutationError(err, epoch, plan.operation_id);
    } finally {
      if (this.mutation === 'apply') this.endMutation();
    }
  }

  /** Cancels the current plan. Requires a fresh, reconciled plan identity. */
  async cancel(): Promise<void> {
    if (this.disposed || this.mutation !== null) return;
    if (!this.connected) {
      this.blocked('Sem conexão com o daemon');
      return;
    }
    const snapshot = this.freshSnapshot();
    if (!snapshot) {
      this.blocked('O estado do sistema não está atualizado');
      return;
    }
    if (!isAdminAvailable(snapshot.status)) {
      this.blocked('Contrato administrativo incompatível ou indisponível');
      return;
    }
    if (isActiveOperation(snapshot.operation)) {
      this.blocked('Há uma operação administrativa em andamento');
      return;
    }
    const plan = snapshot.plan;
    if (!plan || plan.id.length === 0 || plan.consumed) {
      this.blocked('Nenhum plano válido para cancelar');
      return;
    }
    const epoch = this.beginMutation('cancel');
    if (epoch === null) return;
    try {
      const result = await this.api.cancel(plan.id);
      if (this.disposed || epoch !== this.epoch) return;
      if (!isRecord(result) || typeof result.cancelled !== 'boolean') {
        this.markIndeterminate(
          invalidMutationResponse('resposta inválida de cancelamento'),
          plan.operation_id,
        );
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
      if (this.disposed) return;
      this.handleMutationError(err, epoch, plan.operation_id);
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
    this.listeners.clear();
  }

  private async performReconcile(): Promise<void> {
    if (this.disposed || !this.connected) return;
    const epoch = this.epoch;
    try {
      const status = await this.api.status();
      if (this.disposed || !this.connected || epoch !== this.epoch) return;
      if (!isSystemStatusCompatible(status)) {
        this.setRemote({
          kind: 'incompatible',
          reason: 'schema ou capacidades não suportados',
          snapshot: snapshotOf(this.remote),
        });
        return;
      }
      if (this.remote.kind === 'indeterminate') {
        await this.resolveIndeterminate(status, epoch);
        return;
      }
      this.ingestFreshStatus(status, epoch);
    } catch (err: unknown) {
      if (this.disposed || !this.connected || epoch !== this.epoch) return;
      if (this.remote.kind === 'indeterminate') return;
      const reason = describeSystemErrorString(err);
      const previous = snapshotOf(this.remote);
      if (previous) {
        this.setRemote({ kind: 'stale', snapshot: previous, reason });
      } else {
        this.setRemote({ kind: 'disconnected', snapshot: null, reason });
      }
    }
  }

  private async resolveIndeterminate(status: SystemStatus, epoch: number): Promise<void> {
    const operationId =
      this.indeterminateOperationId() ??
      (isAdminOperationShape(status.operation) ? status.operation.id : null);
    if (!operationId) {
      // No specific operation can be queried. A successful status snapshot is the reconciliation.
      this.ingestFreshStatus(status, epoch);
      return;
    }
    const expectedPlanId = this.expectedIndeterminatePlanId(operationId);
    let operation: AdminOperation | null;
    try {
      operation = await this.api.operation(operationId);
    } catch {
      if (this.disposed || epoch !== this.epoch) return;
      // Still unknown: do not let a successful status poll erase the indeterminate operation.
      return;
    }
    if (this.disposed || !this.connected || epoch !== this.epoch) return;
    if (operation !== null) {
      if (!this.operationMatches(operation, operationId, expectedPlanId)) return;
      const previous = snapshotOf(this.remote);
      this.ingestFreshStatus(status, epoch, previous, operation);
      return;
    }
    // A null lookup only resolves when the status payload itself carries matching evidence for the
    // exact operation (and plan, when known). Otherwise the outcome stays indeterminate.
    const statusOperation =
      status.operation &&
      isAdminOperationShape(status.operation) &&
      this.operationMatches(status.operation, operationId, expectedPlanId)
        ? status.operation
        : null;
    if (statusOperation) {
      const previous = snapshotOf(this.remote);
      this.ingestFreshStatus(status, epoch, previous, statusOperation);
      return;
    }
    const pendingPlan = status.pending_plan ?? null;
    if (
      pendingPlan &&
      isAdminPlanShape(pendingPlan) &&
      pendingPlan.operation_id === operationId &&
      (expectedPlanId === null || pendingPlan.id === expectedPlanId)
    ) {
      const previous = snapshotOf(this.remote);
      this.ingestFreshStatus(status, epoch, previous, null);
    }
  }

  private operationMatches(
    operation: AdminOperation,
    operationId: string,
    expectedPlanId: string | null,
  ): boolean {
    if (!isAdminOperationShape(operation)) return false;
    if (operation.id !== operationId) return false;
    if (expectedPlanId !== null && operation.plan_id !== expectedPlanId) return false;
    return true;
  }

  private expectedIndeterminatePlanId(operationId: string): string | null {
    const snapshot = snapshotOf(this.remote);
    if (!snapshot) return null;
    if (snapshot.plan && snapshot.plan.operation_id === operationId) return snapshot.plan.id;
    if (snapshot.operation?.id === operationId) return snapshot.operation.plan_id;
    return snapshot.plan?.id ?? null;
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
        reason: 'schema ou capacidades não suportados',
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
          reason: 'schema ou capacidades não suportados',
          snapshot: snapshotOf(this.remote),
        });
        return;
      }
      const previous = snapshotOf(this.remote);
      const override = status.operation ? undefined : operationFallback;
      this.ingestFreshStatus(status, epoch, previous, override);
    } catch (err: unknown) {
      if (this.disposed || epoch !== this.epoch) return;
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
      throw new Error('plano inválido ou expirado');
    }
    try {
      const authorized = await this.api.authorize(plan.id);
      if (this.disposed || epoch !== this.epoch) return null;
      if (
        !isAdminPlanShape(authorized) ||
        authorized.id !== plan.id ||
        authorized.operation_id !== plan.operation_id
      ) {
        this.markIndeterminate(
          invalidMutationResponse('resposta inválida de autorização'),
          plan.operation_id,
        );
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
      if (isIndeterminateOperationError(err)) {
        this.markIndeterminate(err, plan.operation_id);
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
      throw new Error('plano inválido ou expirado');
    }
    if (plan.authorized_at == null) {
      throw new Error('autorização externa ainda não registrada');
    }
    try {
      const operation = await this.api.apply(plan.id);
      if (this.disposed || epoch !== this.epoch) return;
      if (
        !isAdminOperationShape(operation) ||
        operation.plan_id !== plan.id ||
        operation.id !== plan.operation_id
      ) {
        this.markIndeterminate(
          invalidMutationResponse('resposta inválida de operação'),
          plan.operation_id,
        );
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
      if (isIndeterminateOperationError(err)) {
        this.markIndeterminate(err, plan.operation_id);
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

  private handleMutationError(err: unknown, epoch: number, operationId: string | null): void {
    if (this.disposed) return;
    if (isIndeterminateOperationError(err)) {
      this.markIndeterminate(err, operationId);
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

  private markIndeterminate(err: unknown, operationId: string | null): void {
    if (this.disposed) return;
    const snapshot = snapshotOf(this.remote);
    const reason = describeSystemErrorString(err);
    this.error = describeSystemError(err);
    if (!snapshot) {
      this.setRemote({ kind: 'disconnected', snapshot: null, reason });
      return;
    }
    const resolvedOperationId =
      operationId ?? snapshot.operation?.id ?? snapshot.plan?.operation_id ?? null;
    this.setRemote({
      kind: 'indeterminate',
      snapshot,
      reason,
      operationId: resolvedOperationId,
    });
  }

  private indeterminateOperationId(): string | null {
    if (this.remote.kind !== 'indeterminate') return null;
    return (
      this.remote.operationId ??
      this.remote.snapshot.operation?.id ??
      this.remote.snapshot.plan?.operation_id ??
      null
    );
  }

  private freshSnapshot(): SystemSnapshot | null {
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
  }

  private blocked(message: string): void {
    this.error = { name: 'SystemStateError', message };
    this.emit();
  }

  private setRemote(remote: SystemRemoteState): void {
    this.remote = remote;
    this.emit();
  }

  private buildState(): SystemControllerState {
    const snapshot = snapshotOf(this.remote);
    const operationId =
      this.remote.kind === 'indeterminate' && this.remote.operationId
        ? this.remote.operationId
        : (snapshot?.operation?.id ?? null);
    return {
      remote: this.remote,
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

function planOperationId(plan: AdminPlan | null): string | null {
  return plan?.operation_id ?? null;
}

function invalidMutationResponse(message: string): Error {
  const error = new Error(message);
  error.name = 'InvalidMutationResponseError';
  return error;
}
