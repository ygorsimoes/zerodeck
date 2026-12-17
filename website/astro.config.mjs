import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import react from '@astrojs/react';
import sitemap from '@astrojs/sitemap';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'astro/config';

const root = path.dirname(fileURLToPath(import.meta.url));

function docsWatcher() {
  return {
    name: 'zerodeck-docs-watcher',
    configureServer(server) {
      const docs = path.resolve(root, '../docs');
      const sync = () =>
        spawnSync(process.execPath, [path.join(root, 'scripts/sync-docs.mjs')], {
          stdio: 'inherit',
        });
      for (const dir of [docs, path.resolve(root, '../deploy/update')]) {
        if (!fs.existsSync(dir)) continue;
        fs.watch(dir, { recursive: true }, (_event, filename) => {
          if (!filename) return;
          const name = String(filename);
          if (!name.endsWith('.md')) return;
          sync();
          server.ws.send({ type: 'full-reload' });
        });
      }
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
