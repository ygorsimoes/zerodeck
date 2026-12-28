/**
 * Typed WebSocket client for the QAM administration routes.
 *
 * Every reply is parsed through the protocol validators before reaching the controller, so malformed
 * or stale-schema payloads fail instead of becoming partially trusted state.
 */

import {
  parseAdminCancelResult,
  parseAdminCheckResult,
  parseAdminOperation,
  parseAdminPlan,
  parseSystemStatus,
} from '../../protocol/validation.ts';
import type { WSRouter } from '../../wsrouter.ts';
import type {
  AdminAction,
  AdminCancelResult,
  AdminCheckResult,
  AdminOperation,
  AdminPlan,
  SystemStatus,
} from './types.ts';

export { ProtocolValidationError } from '../../protocol/validation.ts';

type Router = Pick<WSRouter, 'call'>;

/** Typed client for the QAM administration routes with runtime wire validation. */
export class SystemApi {
  private readonly router: Router;

  constructor(router: Router) {
    this.router = router;
  }

  async status(): Promise<SystemStatus> {
    const raw = await this.router.call<[], unknown>('zerodeck/system/status');
    return parseSystemStatus(raw);
  }

  async check(): Promise<AdminCheckResult> {
    const raw = await this.router.call<[], unknown>('zerodeck/system/check');
    return parseAdminCheckResult(raw);
  }

  async plan(action: AdminAction): Promise<AdminPlan> {
    const raw = await this.router.call<[AdminAction], unknown>('zerodeck/system/plan', action);
    return parseAdminPlan(raw);
  }

  async authorize(planId: string): Promise<AdminPlan> {
    const raw = await this.router.call<[string], unknown>('zerodeck/system/authorize', planId);
    return parseAdminPlan(raw);
  }

  async apply(planId: string): Promise<AdminOperation> {
    const raw = await this.router.call<[string], unknown>('zerodeck/system/apply', planId);
    return parseAdminOperation(raw);
  }

  async operation(id: string): Promise<AdminOperation | null> {
    const raw = await this.router.call<[string], unknown>('zerodeck/system/operation', id);
    if (raw === null) return null;
    return parseAdminOperation(raw);
  }

  async cancel(planId: string): Promise<AdminCancelResult> {
    const raw = await this.router.call<[string], unknown>('zerodeck/system/cancel', planId);
    return parseAdminCancelResult(raw);
  }
}
