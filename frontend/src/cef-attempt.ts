/** Identity of one CEF injection attempt, as recorded by the page bootstrap. */
export interface CefInjectionInfo {
  instance: string;
  context: string;
  attempt: string;
  /** Stable mount identity, independent from the CEF attempt that is being confirmed. */
  mount?: string;
}

/**
 * Reads the attempt a frontend bundle was served for from its own module URL.
 *
 * `bootstrap.js` appends the tuple to every module it injects. Taking it from the URL (instead of
 * the mutable page globals) means a module that executes late still identifies itself correctly
 * and cannot acknowledge a newer attempt.
 */
export function readInjection(
  moduleUrl: string,
  fallback?: Partial<CefInjectionInfo>,
): CefInjectionInfo {
  const params = new URL(moduleUrl).searchParams;
  const mount = params.get('cef_mount') ?? fallback?.mount;
  const result: CefInjectionInfo = {
    instance: params.get('cef_instance') ?? fallback?.instance ?? '',
    context: params.get('cef_context') ?? fallback?.context ?? '',
    attempt: params.get('cef_attempt') ?? fallback?.attempt ?? '',
  };
  if (mount !== undefined && mount !== '') result.mount = mount;
  return result;
}

/**
 * Whether this bundle belongs to an older attempt than the one the page is now on. Bundles loaded
 * without an attempt (direct navigation, tests) are never treated as stale.
 */
export function isSuperseded(
  owner: Pick<CefInjectionInfo, 'attempt'>,
  currentAttempt: string | undefined,
): boolean {
  return Boolean(owner.attempt && currentAttempt && owner.attempt !== currentAttempt);
}

/**
 * Adopts a newer injection attempt delivered via `zerodeck:cef-attempt` when an active mount
 * survives a daemon restart or heartbeat-loss re-injection. Rejects empty attempts or events
 * targeting a different CEF context so an unrelated page target cannot hijack this mount. The
 * mount identity stays attached to the live mount even while its attempt changes.
 */
export function adoptCefAttempt(
  current: CefInjectionInfo,
  next: Partial<CefInjectionInfo> | undefined,
): CefInjectionInfo | null {
  const attempt = next?.attempt?.trim();
  if (!attempt) return null;
  if (current.context && next?.context && next.context !== current.context) {
    return null;
  }
  if (current.mount && next?.mount && next.mount !== current.mount) {
    return null;
  }
  const mount = current.mount ?? next?.mount;
  const adopted: CefInjectionInfo = {
    instance: next?.instance ?? current.instance,
    context: next?.context ?? current.context,
    attempt,
  };
  if (mount !== undefined && mount !== '') adopted.mount = mount;
  return adopted;
}
