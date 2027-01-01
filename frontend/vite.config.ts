import { resolve } from 'node:path';
import { defineConfig, type Plugin } from 'vite-plus';
import { playwright } from 'vite-plus/test/browser-playwright';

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
    // Component/unit tests import npm React; production and e2e builds externalize to Steam globals.
    apply(_config, { mode }) {
      return mode !== 'test';
    },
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

const IGNORED_PATHS = [
  'dist/**',
  'dist-e2e/**',
  'node_modules/**',
  'test-results/**',
  'playwright-report/**',
  'src/protocol/generated/**',
  'tests/fixtures/**',
];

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
  lint: {
    plugins: ['eslint', 'typescript', 'oxc', 'unicorn', 'react', 'jsx-a11y', 'vitest'],
    categories: { correctness: 'error', suspicious: 'warn' },
    ignorePatterns: IGNORED_PATHS,
    options: { typeAware: false, typeCheck: false },
    rules: {
      // Tests use node:assert plus the local `rejects` helper around assert.throws.
      'vitest/expect-expect': ['error', { assertFunctionNames: ['assert', 'rejects'] }],
      // Steam/CEF globals and test hooks intentionally use __-prefixed names.
      'eslint/no-underscore-dangle': 'off',
      // The shell predates the React 19 compiler and hooks lint rules; its effects are intentional.
      'react/react-in-jsx-scope': 'off',
      'react/exhaustive-deps': 'off',
      'react/exhaustive-effect-dependencies': 'off',
      'react/refs': 'off',
      'react/set-state-in-effect': 'off',
      'react/no-did-update-set-state': 'off',
      // Dialog keeps role="dialog" on its overlay container for Steam focus/back handling.
      'jsx-a11y/prefer-tag-over-role': 'off',
      // Live collections are deliberately snapshotted before mutation during iteration.
      'unicorn/no-useless-spread': 'off',
      // Existing ordering and event-handler assignment idioms are unchanged by this migration.
      'unicorn/no-array-sort': 'off',
      'unicorn/no-array-reverse': 'off',
      'unicorn/consistent-function-scoping': 'off',
      'unicorn/prefer-add-event-listener': 'off',
      // Pre-existing error/shadowing idioms in src and test helpers are left as-is.
      'eslint/preserve-caught-error': 'off',
      'eslint/no-shadow': 'off',
      'typescript/no-extraneous-class': 'off',
      'typescript/no-this-alias': 'off',
    },
  },
  fmt: {
    printWidth: 100,
    tabWidth: 2,
    useTabs: false,
    singleQuote: true,
    sortPackageJson: false,
    ignorePatterns: IGNORED_PATHS,
  },
  test: {
    projects: [
      {
        extends: true,
        test: {
          name: 'unit',
          environment: 'node',
          include: ['tests/**/*.test.{ts,tsx}'],
        },
      },
      {
        extends: true,
        // Pre-bundle the browser test runtime so a cold cache never reloads mid-run.
        optimizeDeps: {
          include: ['react', 'react-dom/client', 'vite-plus/test/browser'],
        },
        test: {
          name: 'browser',
          include: ['tests/browser/**/*.spec.tsx'],
          setupFiles: ['./tests/browser/setup.ts'],
          browser: {
            enabled: true,
            headless: true,
            screenshotFailures: false,
            // The dev image installs Playwright Chromium under PLAYWRIGHT_BROWSERS_PATH=/ms-playwright;
            // Playwright resolves that matching revision itself, so no local browser download is needed.
            provider: playwright(),
            instances: [{ browser: 'chromium' }],
          },
        },
      },
    ],
  },
});
