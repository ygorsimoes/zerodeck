/**
 * Resolves the window/document that actually displays Steam's visible UI.
 *
 * `SharedJSContext` is a 1×1 document in shipped clients. The panel must never be mounted there
 * when a visible Big Picture or QAM window is available.
 */

/** The visible window/document pair that owns the QAM panel, focus and plugin UI. */
export interface QamContext {
  window: Window;
  document: Document;
}

/** Injectable window candidates for resolving a visible browser context. */
export interface SurfaceScope {
  document?: Document;
  windows?: Array<Window | null>;
  top?: Window | null;
}

interface Candidate {
  window: Window;
  document: Document;
  score: number;
}

function usable(window: Window | null | undefined): Candidate | undefined {
  if (!window) return undefined;
  let document: Document;
  try {
    document = window.document;
  } catch {
    return undefined;
  }
  if (!document || document.visibilityState === 'hidden') return undefined;
  if (window.innerWidth <= 1 || window.innerHeight <= 1) return undefined;

  const title = `${document.title ?? ''} ${window.name ?? ''}`.toLowerCase();
  let score = 1;
  if (title.includes('big picture')) score = 3;
  else if (title.includes('quickaccess') || title.includes('quick access')) score = 2;
  else if (title.includes('sharedjscontext')) score = 0;
  return { window, document, score };
}

function candidateWindows(scope: SurfaceScope): Array<Window | null> {
  const windows: Array<Window | null> = [];
  if (scope.document?.defaultView) windows.push(scope.document.defaultView);
  if (scope.top) windows.push(scope.top);
  for (const window of scope.windows ?? []) windows.push(window);
  return windows;
}

/** Returns the highest-priority usable visible context, or `null` when none exists. */
export function resolveVisibleContext(
  scope: SurfaceScope = globalThis as SurfaceScope,
): QamContext | null {
  let best: Candidate | undefined;
  const seen = new Set<Window>();
  for (const window of candidateWindows(scope)) {
    if (!window || seen.has(window)) continue;
    seen.add(window);
    const candidate = usable(window);
    if (!candidate) continue;
    if (!best || candidate.score > best.score) best = candidate;
  }
  return best ? { window: best.window, document: best.document } : null;
}

/** Browser globals searched when discovering the visible context. */
export interface SurfaceGlobalScope extends SurfaceScope {
  parent?: Window | null;
  frames?: ArrayLike<Window>;
}

/**
 * Discovers the visible context from the browser globals. It never opens or navigates a window;
 * inaccessible cross-origin windows are ignored by `resolveVisibleContext`.
 */
export function discoverVisibleContext(
  scope: SurfaceGlobalScope = globalThis as unknown as SurfaceGlobalScope,
): QamContext | null {
  const windows: Array<Window | null> = [];
  if (scope.document?.defaultView) windows.push(scope.document.defaultView);
  if (scope.top) windows.push(scope.top);
  if (scope.parent) windows.push(scope.parent);
  if (scope.frames) {
    for (let index = 0; index < scope.frames.length; index += 1) {
      windows.push(scope.frames[index] ?? null);
    }
  }
  windows.push(globalThis as unknown as Window);
  return resolveVisibleContext({ document: scope.document, top: scope.top, windows });
}
