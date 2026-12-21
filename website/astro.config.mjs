import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import react from '@astrojs/react';
import sitemap from '@astrojs/sitemap';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'astro/config';
import { invalidateDocs } from './src/lib/source.ts';

const root = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(root, '..');

function docsWatcher() {
  return {
    name: 'zerodeck-docs-watcher',
    apply: 'serve',
    configureServer(server) {
      const docs = path.join(repoRoot, 'docs');
      const docsAssets = path.join(docs, 'assets');
      const watchedFiles = [
        path.join(repoRoot, 'SECURITY.md'),
        path.join(repoRoot, 'CONTRIBUTING.md'),
        path.join(repoRoot, 'deploy/update/RELEASE.md'),
      ];
      const watched = [docs, docsAssets, ...watchedFiles];
      for (const target of watched) {
        if (fs.existsSync(target)) server.watcher.add(target);
      }

      const isDocsContent = (absolute) =>
        absolute.startsWith(`${docs}${path.sep}`) &&
        (absolute.endsWith('.md') || path.basename(absolute) === 'meta.json');

      const isRelevant = (file) => {
        if (!file) return false;
        const absolute = path.resolve(file);
        if (watchedFiles.includes(absolute)) return true;
        if (absolute === docsAssets || absolute.startsWith(`${docsAssets}${path.sep}`)) return true;
        return isDocsContent(absolute);
      };

      let timer;
      let pendingContentChange = false;
      let syncQueue = Promise.resolve();
      const runSync = (contentChanged) =>
        new Promise((resolve) => {
          const child = spawn(process.execPath, [path.join(root, 'scripts/sync-docs.mjs')], {
            stdio: 'inherit',
          });
          child.on('error', (error) => {
            server.config.logger.error(`[docs-sync] ${error.message}`);
            resolve();
          });
          child.on('exit', (code) => {
            if (code === 0) {
              if (contentChanged) invalidateDocs();
              server.ws.send({ type: 'full-reload' });
            } else {
              server.config.logger.error(`[docs-sync] sync-docs exited with code ${code}`);
            }
            resolve();
          });
        });

      const scheduleSync = (event, file) => {
        if (event !== 'add' && event !== 'change' && event !== 'unlink') return;
        if (!isRelevant(file)) return;
        const absolute = path.resolve(file);
        const isContent = watchedFiles.includes(absolute) || isDocsContent(absolute);
        if (isContent) pendingContentChange = true;
        clearTimeout(timer);
        timer = setTimeout(() => {
          const contentChanged = pendingContentChange;
          pendingContentChange = false;
          syncQueue = syncQueue.then(() => runSync(contentChanged));
        }, 100);
      };

      server.watcher.on('all', scheduleSync);
      server.httpServer?.once('close', () => {
        clearTimeout(timer);
        server.watcher.off('all', scheduleSync);
      });
    },
  };
}

export default defineConfig({
  site: 'https://ygorsimoes.github.io',
  base: '/zerodeck',
  output: 'static',
  trailingSlash: 'always',
  integrations: [react(), sitemap()],
  vite: {
    plugins: [tailwindcss(), docsWatcher()],
  },
});
