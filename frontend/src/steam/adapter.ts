/**
 * Detects which module system the running Steam client uses.
 *
 * Steam Stable ships Webpack chunks. Steam Beta ships native ES modules (Vite/Rolldown). Detecting
 * the client is separate from discovering React: plugin code can run whenever `SP_REACT`,
 * `SP_JSX` and `SP_REACTDOM` are available, regardless of how the page produced them.
 */

/** Module system detected in the running Steam client. */
export type SteamClientMode = 'webpack' | 'esm' | 'unknown';

/** Read-only capabilities observed on the Steam page during bootstrap. */
export interface SteamEnvironment {
  mode: SteamClientMode;
  hasReactGlobals: boolean;
  hasWebpackChunk: boolean;
  hasEsmLibrary: boolean;
}

/** Browser globals inspected for Steam runtime detection. */
export interface AdapterScope {
  SP_REACT?: unknown;
  SP_REACTDOM?: unknown;
  webpackChunksteamui?: unknown;
  document?: Pick<Document, 'querySelector'>;
}

function hasEsmLibrary(scope: AdapterScope): boolean {
  try {
    return Boolean(scope.document?.querySelector('script[type="module"][src*="library.js"]'));
  } catch {
    // A restricted document must not make bootstrap fail while only detecting the client.
    return false;
  }
}

/** Reads the capabilities of the current Steam page without mutating it. */
export function detectSteamEnvironment(
  scope: AdapterScope = globalThis as AdapterScope,
): SteamEnvironment {
  const hasWebpackChunk = Array.isArray(scope.webpackChunksteamui);
  const esm = hasEsmLibrary(scope);
  return {
    mode: hasWebpackChunk ? 'webpack' : esm ? 'esm' : 'unknown',
    hasReactGlobals: Boolean(scope.SP_REACT && scope.SP_REACTDOM),
    hasWebpackChunk,
    hasEsmLibrary: esm,
  };
}

/** Bootstrap path selected for the detected environment. */
export type BootstrapStrategy = 'globals' | 'webpack' | 'esm' | 'unknown';

/** Chooses the bootstrap path that can actually run in the detected page. */
export function selectBootstrapStrategy(environment: SteamEnvironment): BootstrapStrategy {
  if (environment.hasReactGlobals) return 'globals';
  if (environment.hasWebpackChunk) return 'webpack';
  if (environment.hasEsmLibrary) return 'esm';
  return 'unknown';
}
