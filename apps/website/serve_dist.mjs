// Minimal static server for the Blood website build (no npm dependencies).
//
// Usage: node apps/website/serve_dist.mjs [--dir website/dist-blood] [--port 4322]
// Serves the build under /zerodeck/ (the GitHub Pages subpath), including the Pagefind bundle.
import { createReadStream, existsSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const PREFIX = '/zerodeck';
const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.woff2': 'font/woff2',
  '.txt': 'text/plain; charset=utf-8',
  '.md': 'text/markdown; charset=utf-8',
  '.xml': 'application/xml; charset=utf-8',
  '.wasm': 'application/wasm',
  '.pagefind': 'application/wasm',
  '.pf_index': 'application/octet-stream',
  '.pf_fragment': 'application/octet-stream',
  '.pf_meta': 'application/octet-stream',
  '.pf_filter': 'application/octet-stream',
  '.pf_sort': 'application/octet-stream',
};

export function contentTypeFor(file) {
  return TYPES[path.extname(file)] ?? 'application/octet-stream';
}

export function createStaticServer({ root, prefix = PREFIX, notFoundPage = true } = {}) {
  const rootDir = path.resolve(root ?? 'website/dist-blood');
  return createServer((request, response) => {
    const method = request.method ?? 'GET';
    if (method !== 'GET' && method !== 'HEAD') {
      response.writeHead(405, { allow: 'GET, HEAD' }).end('method not allowed');
      return;
    }
    const url = new URL(request.url ?? '/', 'http://127.0.0.1');
    if (!url.pathname.startsWith(`${prefix}/`) && url.pathname !== prefix) {
      response.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' }).end('not found');
      return;
    }
    let relative = '';
    try {
      relative = decodeURIComponent(url.pathname.slice(prefix.length));
    } catch {
      response.writeHead(400, { 'content-type': 'text/plain; charset=utf-8' }).end('bad request');
      return;
    }
    if (relative.endsWith('/')) relative += 'index.html';
    const file = path.resolve(rootDir, `.${relative}`);
    const inRoot = file === rootDir || file.startsWith(`${rootDir}${path.sep}`);
    if (!inRoot) {
      response.writeHead(403, { 'content-type': 'text/plain; charset=utf-8' }).end('forbidden');
      return;
    }
    let target = file;
    if (existsSync(target) && statSync(target).isDirectory()) target = path.join(target, 'index.html');
    if (!existsSync(target) || !statSync(target).isFile()) {
      if (notFoundPage) {
        const missing = path.join(rootDir, '404.html');
        if (existsSync(missing)) {
          response.writeHead(404, { 'content-type': 'text/html; charset=utf-8' });
          if (method === 'HEAD') response.end();
          else createReadStream(missing).pipe(response);
          return;
        }
      }
      response.writeHead(404, { 'content-type': 'text/plain; charset=utf-8' }).end('not found');
      return;
    }
    response.writeHead(200, {
      'content-type': contentTypeFor(target),
      'content-length': statSync(target).size,
    });
    if (method === 'HEAD') {
      response.end();
      return;
    }
    createReadStream(target).pipe(response);
  });
}

function parseArgs(argv) {
  const options = {
    root: path.resolve(import.meta.dirname, '../../website/dist-blood'),
    port: Number(process.env.ZERODECK_WEBSITE_BLOOD_PORT ?? 4322),
    host: '127.0.0.1',
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--dir' && argv[i + 1]) options.root = path.resolve(argv[++i]);
    else if (arg === '--port' && argv[i + 1]) options.port = Number(argv[++i]);
    else if (arg === '--host' && argv[i + 1]) options.host = argv[++i];
    else throw new Error(`unknown argument: ${arg}`);
  }
  return options;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  const options = parseArgs(process.argv.slice(2));
  const server = createStaticServer({ root: options.root });
  server.listen(options.port, options.host, () => {
    console.log(`serving ${options.root} at http://${options.host}:${options.port}${PREFIX}/`);
  });
}
