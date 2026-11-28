/**
 * Finds Steam's webpack module exports and installs the globals the frontend bundle externalizes.
 * This runs before `index.js`; importing React first would fail because the shim reads these globals
 * during module evaluation.
 */

export interface SteamGlobals {
  react: Record<string, unknown>;
  reactDom: Record<string, unknown>;
  jsx: Record<string, unknown>;
}

type ModuleExports = Record<string, unknown>;

interface WebpackModule {
  exports?: unknown;
}

interface WebpackRequire {
  c?: Record<string, WebpackModule>;
}

type GlobalScope = typeof globalThis & {
  webpackChunksteamui?: unknown[];
  SP_REACT?: Record<string, unknown>;
  SP_REACTDOM?: Record<string, unknown>;
  SP_JSX?: Record<string, unknown>;
};

function asExports(value: unknown): ModuleExports | undefined {
  return value !== null && typeof value === 'object' ? (value as ModuleExports) : undefined;
}

function createJsxFallback(react: ModuleExports): ModuleExports {
  const createElement = react.createElement as
    | ((type: unknown, props: unknown, ...children: unknown[]) => unknown)
    | undefined;
  if (!createElement) return {};
  const jsx = (type: unknown, props: unknown, key?: unknown) => {
    const { children, ...rest } = (props ?? {}) as Record<string, unknown>;
    return createElement(type, key === undefined ? rest : { ...rest, key }, children);
  };
  return { jsx, jsxs: jsx, Fragment: react.Fragment };
}

/** Selects the React, ReactDOM and JSX runtimes from a module export set. */
export function selectSteamGlobals(modules: Iterable<unknown>): SteamGlobals | undefined {
  let react: ModuleExports | undefined;
  let reactDom: ModuleExports | undefined;
  let jsx: ModuleExports | undefined;
  for (const value of modules) {
    const exports = asExports(value);
    if (!exports) continue;
    if (!react && exports.Component && exports.PureComponent && exports.useLayoutEffect) {
      react = exports;
    }
    if (
      !reactDom &&
      (exports.createRoot ||
        exports.__DOM_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE) &&
      exports.createPortal
    ) {
      reactDom = exports;
    }
    if (!jsx && (exports.jsx || exports.jsxs)) {
      jsx = exports;
    }
  }
  if (!react || !reactDom) return undefined;
  return { react, reactDom, jsx: jsx ?? createJsxFallback(react) };
}

function findWebpackRequire(scope: GlobalScope): WebpackRequire | undefined {
  const chunks = scope.webpackChunksteamui;
  if (!Array.isArray(chunks)) return undefined;
  let webpackRequire: WebpackRequire | undefined;
  try {
    chunks.push([
      ['zerodeck-bootstrap'],
      {},
      (require: WebpackRequire) => {
        webpackRequire = require;
      },
    ]);
  } catch {
    return undefined;
  }
  return webpackRequire;
}

/** Installs Steam globals from the page's module cache. Returns false when React is unavailable. */
export function installSteamGlobals(scope: GlobalScope = globalThis as GlobalScope): boolean {
  if (scope.SP_REACT && scope.SP_REACTDOM) {
    scope.SP_JSX ??= createJsxFallback(scope.SP_REACT);
    return true;
  }
  const require = findWebpackRequire(scope);
  const modules = Object.values(require?.c ?? {})
    .map((module) => module.exports)
    .filter((exports) => exports !== undefined);
  const selected = selectSteamGlobals(modules);
  if (!selected) return false;
  scope.SP_REACT = selected.react;
  scope.SP_REACTDOM = selected.reactDom;
  scope.SP_JSX = selected.jsx;
  return true;
}
