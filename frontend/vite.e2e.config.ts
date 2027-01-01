import { resolve } from 'node:path';
import { defineConfig } from 'vite-plus';

/**
 * Browser E2E bundle: unlike the production config it bundles React instead of externalizing it to
 * Steam globals. The harness installs those globals before importing the real bootstrap.
 */
export default defineConfig({
  build: {
    outDir: 'dist-e2e',
    emptyOutDir: true,
    sourcemap: true,
    target: 'es2024',
    rolldownOptions: {
      input: {
        harness: resolve(import.meta.dirname, 'e2e/harness.ts'),
      },
      output: {
        format: 'es',
        entryFileNames: '[name].js',
        chunkFileNames: 'chunk-[hash].js',
      },
    },
  },
});
