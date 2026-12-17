import { resolve } from 'node:path';
import { defineConfig, type Plugin } from 'vite';

import { STEAM_GLOBAL_CONTRACT } from './src/steam/contract.ts';

const STEAM_GLOBAL_MODULES: Record<string, { globalKey: string; namedExports: string[] }> =
  Object.fromEntries(
    Object.entries(STEAM_GLOBAL_CONTRACT).map(([pkg, contract]) => [
      pkg,
      { globalKey: contract.globalKey, namedExports: Object.keys(contract.exports) },
    ]),
  );

export function renderSteamGlobalModule(pkg: string, globalKey: string): string {
  const entry = STEAM_GLOBAL_MODULES[pkg];
  const named = entry ? entry.namedExports : [];
  const lines = [`const g = globalThis[${JSON.stringify(globalKey)}];`, 'export default g;'];
  for (const name of named) {
    lines.push(`export const ${name} = g?.${name};`);
  }
  return `${lines.join('\n')}\n`;
}

const NPM_REACT_RUNTIME_MARKERS = [
  '__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE',
  '__DOM_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE',
] as const;

/** Whether a Rollup module id resolves to an npm React or ReactDOM runtime package. */
export function isNpmReactModuleId(id: string): boolean {
  const normalized = id.replaceAll('\\', '/');
  return /(?:^|\/)node_modules\/(?:\.pnpm\/[^/]+\/node_modules\/)?react(?:-dom)?\//.test(
    normalized,
  );
}

/** Fails the production build if npm React runtime code or module ids enter any output chunk. */
export function assertNoNpmReactBundle(
  moduleIds: Iterable<string>,
  bundle: Record<string, unknown>,
): void {
  const offenders = new Set<string>();
  for (const id of moduleIds) {
    if (isNpmReactModuleId(id)) offenders.add(id);
  }
  for (const [fileName, output] of Object.entries(bundle)) {
    if (!output || typeof output !== 'object') continue;
    const chunk = output as {
      type?: string;
      code?: unknown;
      modules?: Record<string, unknown>;
    };
    if (chunk.type !== 'chunk') continue;
    if (chunk.modules) {
      for (const id of Object.keys(chunk.modules)) {
        if (isNpmReactModuleId(id)) offenders.add(id);
      }
    }
    if (typeof chunk.code !== 'string') continue;
    for (const marker of NPM_REACT_RUNTIME_MARKERS) {
      if (chunk.code.includes(marker)) {
        throw new Error(
          `[zerodeck] production bundle ${fileName} contains npm React runtime code (${marker})`,
        );
      }
    }
  }
  if (offenders.size > 0) {
    throw new Error(
      `[zerodeck] production bundle must externalize Steam React instead of bundling npm modules: ${[
        ...offenders,
      ].join(', ')}`,
    );
  }
}

export function steamExternalsPlugin(): Plugin {
  const prefix = '\0steam-global:';
  return {
    name: 'zerodeck-steam-globals',
    enforce: 'pre',
    resolveId(source) {
      if (Object.hasOwn(STEAM_GLOBAL_MODULES, source)) {
        return `${prefix}${source}`;
      }
      if (
        source === 'react' ||
        source === 'react-dom' ||
        source.startsWith('react/') ||
        source.startsWith('react-dom/')
      ) {
        throw new Error(
          `[zerodeck] React import "${source}" is not mapped in STEAM_GLOBAL_CONTRACT; add it to the contract instead of bundling npm React`,
        );
      }
      return null;
    },
    load(id) {
      if (!id.startsWith(prefix)) return null;
      const pkg = id.slice(prefix.length);
      if (!Object.hasOwn(STEAM_GLOBAL_MODULES, pkg)) return null;
      const entry = STEAM_GLOBAL_MODULES[pkg];
      return entry ? renderSteamGlobalModule(pkg, entry.globalKey) : null;
    },
    generateBundle(_options, bundle) {
      assertNoNpmReactBundle(this.getModuleIds(), bundle as Record<string, unknown>);
    },
  };
}

export default defineConfig({
  plugins: [steamExternalsPlugin()],
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    sourcemap: true,
    target: 'es2024',
    rolldownOptions: {
      input: {
        index: resolve(import.meta.dirname, 'src/index.ts'),
        bootstrap: resolve(import.meta.dirname, 'src/bootstrap.ts'),
        fallback: resolve(import.meta.dirname, 'src/fallback.ts'),
      },
      output: {
        format: 'es',
        entryFileNames: '[name].js',
        chunkFileNames: 'chunk-[hash].js',
      },
    },
  },
});
