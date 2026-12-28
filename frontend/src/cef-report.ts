/**
 * Reports what the injected bootstrap found to the daemon, bound to the exact instance, CEF target
 * and attempt that produced the page. The daemon rejects a stale report instead of letting an old
 * page overwrite the diagnosis of a newer one.
 *
 * The report is best-effort: a page that cannot reach the daemon still shows its local fallback and
 * never throws from here.
 */

/** Tuple identifying the CEF instance, context and attempt that produced this page. */
export interface CefInjectionInfo {
  instance?: string;
  context?: string;
  attempt?: string;
}

/** Reported bootstrap result: active runtime, recognized unsupported runtime, or failure. */
export type BootstrapOutcome = 'ready' | 'incompatible' | 'failed';

/** Body of one `/cef/bootstrap` report; a missing reason means the strategy succeeded. */
export interface BootstrapReport {
  outcome: BootstrapOutcome;
  strategy: string;
  reason?: string;
}

/** Injectable transport and non-fatal error sink for {@link reportBootstrap}. */
export interface ReportDeps {
  fetch?: typeof fetch;
  /** Receives a non-fatal transport failure so the page can log it once. */
  onError?: (error: unknown) => void;
}

/** Identical successful reports for one attempt are sent once; a retry after failure is allowed. */
let lastReportKey: string | undefined;

/** Returns the daemon origin for an absolute loopback frontend base, or `null`. */
export function absoluteOrigin(frontendBase: string): string | null {
  try {
    const url = new URL(frontendBase);
    return url.protocol === 'http:' || url.protocol === 'https:' ? url.origin : null;
  } catch {
    // A relative base belongs to a page served by something other than the daemon; the daemon
    // origin cannot be inferred without guessing.
    return null;
  }
}

/** Resets the in-process deduplication; tests use it between cases. */
export function resetReportState(): void {
  lastReportKey = undefined;
}

/**
 * Sends one bootstrap report. Returns `true` only when the daemon accepted it; every other
 * outcome returns `false` without throwing.
 */
export async function reportBootstrap(
  frontendBase: string,
  injection: CefInjectionInfo,
  report: BootstrapReport,
  deps: ReportDeps = {},
): Promise<boolean> {
  const { instance, context, attempt } = injection;
  if (!instance || !context || !attempt) return false;
  const origin = absoluteOrigin(frontendBase);
  if (!origin) return false;

  const key = `${attempt}:${report.outcome}:${report.strategy}:${report.reason ?? ''}:${context}`;
  if (key === lastReportKey) return false;

  const doFetch = deps.fetch ?? globalThis.fetch;
  try {
    const tokenResponse = await doFetch(`${origin}/auth/token`, { cache: 'no-store' });
    if (!tokenResponse.ok) return false;
    const token = (await tokenResponse.text()).trim();
    if (!token) return false;

    const response = await doFetch(`${origin}/cef/bootstrap`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'X-Decky-Auth': token },
      body: JSON.stringify({
        instance,
        context,
        attempt,
        outcome: report.outcome,
        strategy: report.strategy,
        reason: report.reason,
      }),
    });
    if (!response.ok) {
      deps.onError?.(new Error(`bootstrap report answered HTTP ${response.status}`));
      return false;
    }
    lastReportKey = key;
    return true;
  } catch (error: unknown) {
    deps.onError?.(error);
    return false;
  }
}
