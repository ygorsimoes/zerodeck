/** Detects the UI runtime without executing modules or mutating the page. */

export type SteamRuntimeKind = 'webpack' | 'vite' | 'esm' | 'unknown';

export interface SteamRuntime {
  kind: SteamRuntimeKind;
  evidence: string[];
}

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
