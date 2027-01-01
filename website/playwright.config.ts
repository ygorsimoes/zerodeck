import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { defineConfig } from '@playwright/test';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

export default defineConfig({
  testDir: './tests',
  outputDir: path.join(repoRoot, 'website/test-results'),
  testMatch: '**/*.spec.ts',
  fullyParallel: true,
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  reporter: process.env.CI
    ? [['list'], ['junit', { outputFile: 'website/test-results/junit.xml' }]]
    : 'list',
  use: {
    baseURL: 'http://127.0.0.1:4322',
    trace: 'off',
    video: 'off',
    screenshot: 'off',
  },
  webServer: {
    command: 'node apps/website/serve_dist.mjs',
    cwd: repoRoot,
    url: 'http://127.0.0.1:4322/zerodeck/',
    reuseExistingServer: !process.env.CI,
    timeout: 30_000,
  },
});
