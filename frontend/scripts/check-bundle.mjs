// Post-build guard: production entries must read React from Steam's globals, never bundle npm
// react/react-dom runtime code. The Vite plugin rejects the import graph; this script verifies the
// written dist files as a second independent check.
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const DIST = fileURLToPath(new URL('../dist', import.meta.url));
const REQUIRED_ENTRIES = ['index.js', 'bootstrap.js', 'fallback.js'];
const NPM_REACT_RUNTIME_MARKERS = [
  '__CLIENT_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE',
  '__DOM_INTERNALS_DO_NOT_USE_OR_WARN_USERS_THEY_CANNOT_UPGRADE',
];

function javascriptFiles(directory) {
  const files = [];
  for (const entry of readdirSync(directory)) {
    const path = join(directory, entry);
    if (statSync(path).isDirectory()) {
      files.push(...javascriptFiles(path));
    } else if (entry.endsWith('.js')) {
      files.push(path);
    }
  }
  return files;
}

export function checkBundleDirectory(directory = DIST) {
  if (!existsSync(directory)) {
    throw new Error(`[zerodeck] frontend dist directory does not exist: ${directory}`);
  }
  for (const entry of REQUIRED_ENTRIES) {
    if (!existsSync(join(directory, entry))) {
      throw new Error(`[zerodeck] production bundle is missing ${entry}`);
    }
  }
  for (const file of javascriptFiles(directory)) {
    const source = readFileSync(file, 'utf8');
    for (const marker of NPM_REACT_RUNTIME_MARKERS) {
      if (source.includes(marker)) {
        throw new Error(`[zerodeck] ${file} contains bundled npm React runtime code (${marker})`);
      }
    }
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  checkBundleDirectory();
  console.log('[zerodeck] production bundle verified: no npm React runtime code');
}
