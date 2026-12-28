/** Read-only module registry used to locate QAM renderers. */

/** One module id and its exported value as exposed by the runtime registry. */
export interface ModuleEntry {
  id: string;
  exports: unknown;
}

/** Bounded read-only view over the runtime's module cache. */
export interface ModuleRegistry {
  modules(): ModuleEntry[];
}

const MODULE_LIMIT = 5_000;

interface WebpackModule {
  exports?: unknown;
}

interface WebpackRequire {
  (id: string): unknown;
  m?: Record<string, unknown>;
  c?: Record<string, WebpackModule>;
}

/** Browser scope checked for a Webpack chunk registry. */
export interface WebpackScope {
  webpackChunksteamui?: unknown[];
}

/** Browser scope checked for Steam's observable ESM module list. */
export interface EsmScope {
  __steamEsm?: {
    modules?: Array<{ id?: string; exports?: unknown }>;
  };
}

/** Builds a bounded registry from the live Webpack module cache. */
export function createWebpackRegistry(scope: WebpackScope): ModuleRegistry | undefined {
  const chunks = scope.webpackChunksteamui;
  if (!Array.isArray(chunks)) return undefined;
  let require: WebpackRequire | undefined;
  try {
    chunks.push([
      [Symbol('zerodeck-registry')],
      {},
      (webpackRequire: WebpackRequire) => {
        require = webpackRequire;
      },
    ]);
  } catch {
    return undefined;
  }
  const cache = require?.c;
  if (!cache) {
    if (typeof require !== 'function' || !require.m) return undefined;
    const factories = Object.entries(require.m)
      .slice(0, MODULE_LIMIT)
      .filter(
        ([, factory]) =>
          typeof factory === 'function' &&
          Function.prototype.toString.call(factory).includes('QuickAccessMenuBrowserView'),
      );
    const match = factories[0];
    if (factories.length !== 1 || !match) return undefined;
    try {
      const id = match[0];
      const exports = require(id);
      return { modules: () => [{ id, exports }] };
    } catch {
      return undefined;
    }
  }
  return {
    modules(): ModuleEntry[] {
      const entries: ModuleEntry[] = [];
      let visited = 0;
      for (const id of Object.keys(cache)) {
        if (visited >= MODULE_LIMIT) break;
        visited += 1;
        const exports = cache[id]?.exports;
        if (exports !== undefined) entries.push({ id, exports });
      }
      return entries;
    },
  };
}

/** Builds a bounded registry from the ESM runtime's observable module list. */
export function createEsmRegistry(scope: EsmScope): ModuleRegistry | undefined {
  const modules = scope.__steamEsm?.modules;
  if (!Array.isArray(modules)) return undefined;
  return {
    modules(): ModuleEntry[] {
      const entries: ModuleEntry[] = [];
      for (const [index, module] of modules.entries()) {
        if (index >= MODULE_LIMIT) break;
        if (module.exports !== undefined) {
          entries.push({ id: module.id ?? String(index), exports: module.exports });
        }
      }
      return entries;
    },
  };
}
