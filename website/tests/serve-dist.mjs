import { createReadStream, existsSync, statSync } from 'node:fs';
import { createServer } from 'node:http';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '../dist');
const prefix = '/zerodeck';
const types = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.txt': 'text/plain; charset=utf-8',
  '.md': 'text/markdown; charset=utf-8',
  '.xml': 'application/xml; charset=utf-8',
};

createServer((request, response) => {
  const url = new URL(request.url ?? '/', 'http://127.0.0.1');
  if (!url.pathname.startsWith(`${prefix}/`) && url.pathname !== prefix) {
    response.writeHead(404).end('not found');
    return;
  }
  let relative = decodeURIComponent(url.pathname.slice(prefix.length));
  if (relative.endsWith('/')) relative += 'index.html';
  let file = path.join(root, relative);
  if (!file.startsWith(root)) {
    response.writeHead(403).end('forbidden');
    return;
  }
  if (!existsSync(file)) {
    response.writeHead(404, { 'content-type': 'text/html; charset=utf-8' }).end('not found');
    return;
  }
  if (statSync(file).isDirectory()) file = path.join(file, 'index.html');
  if (!existsSync(file)) {
    response.writeHead(404).end('not found');
    return;
  }
  response.writeHead(200, {
    'content-type': types[path.extname(file)] ?? 'application/octet-stream',
  });
  createReadStream(file).pipe(response);
}).listen(4322, '127.0.0.1');
