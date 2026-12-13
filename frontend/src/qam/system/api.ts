import type { WSRouter } from '../../wsrouter.ts';
import type {
  AdminAction,
  AdminCheckResult,
  AdminOperation,
  AdminPlan,
  SystemStatus,
} from './types.ts';

type Router = Pick<WSRouter, 'call'>;

/** Typed client for the QAM administration routes. */
export class SystemApi {
  private readonly router: Router;

  constructor(router: Router) {
    this.router = router;
  }

  status(): Promise<SystemStatus> {
    return this.router.call<[], SystemStatus>('zerodeck/system/status');
  }

  check(): Promise<AdminCheckResult> {
    return this.router.call<[], AdminCheckResult>('zerodeck/system/check');
  }

  plan(action: AdminAction): Promise<AdminPlan> {
    return this.router.call<[AdminAction], AdminPlan>('zerodeck/system/plan', action);
  }

  authorize(planId: string): Promise<AdminPlan> {
    return this.router.call<[string], AdminPlan>('zerodeck/system/authorize', planId);
  }

  apply(planId: string): Promise<AdminOperation> {
    return this.router.call<[string], AdminOperation>('zerodeck/system/apply', planId);
  }

  operation(id: string): Promise<AdminOperation | null> {
    return this.router.call<[string], AdminOperation | null>('zerodeck/system/operation', id);
  }

  cancel(planId: string): Promise<{ cancelled: boolean }> {
    return this.router.call<[string], { cancelled: boolean }>('zerodeck/system/cancel', planId);
  }

  uninstall(planId: string): Promise<AdminOperation> {
    return this.router.call<[string], AdminOperation>('zerodeck/system/uninstall', planId);
  }
}
