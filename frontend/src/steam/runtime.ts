/** Detects the UI runtime without executing modules or mutating the page. */

/** UI module runtime detected in the Steam page. */
export type SteamRuntimeKind = 'webpack' | 'vite' | 'esm' | 'unknown';

/** Detected runtime kind plus the signals that identified it. */
export interface SteamRuntime {
  kind: SteamRuntimeKind;
  evidence: string[];
}

/** Browser globals and document inspected without executing page modules. */
export interface RuntimeScope {
  webpackChunksteamui?: unknown;
  __vite__?: unknown;
  __steamEsm?: unknown;
  document?: Pick<Document, 'querySelector'>;
}

function hasModuleLibrary(scope: RuntimeScope): boolean {
  try {
    return Boolean(scope.document?.querySelector('script[type="module"][src*="library.js"]'));
  } catch {
    return false;
  }
}

/** Classifies the Steam UI runtime from globals in priority order without mutating the page. */
export function detectRuntime(scope: RuntimeScope = globalThis as RuntimeScope): SteamRuntime {
  if (Array.isArray(scope.webpackChunksteamui)) {
    return { kind: 'webpack', evidence: ['webpackChunksteamui'] };
  }
  if (scope.__vite__ !== undefined) {
    return { kind: 'vite', evidence: ['__vite__'] };
  }
  if (scope.__steamEsm !== undefined || hasModuleLibrary(scope)) {
    return {
      kind: 'esm',
      evidence: [scope.__steamEsm !== undefined ? '__steamEsm' : 'module library'],
    };
  }
  return { kind: 'unknown', evidence: [] };
}
