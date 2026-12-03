import { defineConfig } from '@playwright/test';

/**
 * Packaged browser suite.
 *
 * It runs against an already packaged daemon that serves the production frontend plus the test
 * `e2e.html`/`harness.js` assets (see `deploy/update/tests/README.md`). It never starts a dev server:
 * the point is to exercise the exact bundle and the real worker RPC, not a Vite preview.
 */
export default defineConfig({
  testDir: './e2e/specs',
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 30_000,
  expect: { timeout: 10_000 },
  reporter: [['list'], ['junit', { outputFile: 'test-results/junit.xml' }]],
  use: {
    baseURL: process.env.ZERODECK_E2E_URL ?? 'http://127.0.0.1:1337',
    actionTimeout: 5_000,
    // Traces capture network traffic and page snapshots; keep them off until a redaction check
    // exists for the auth token and sensitive payloads.
    trace: 'off',
    video: 'off',
    screenshot: 'only-on-failure',
  },
});
