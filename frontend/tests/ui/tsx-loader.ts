/**
 * Test-only loader that lets `node --test` import the TSX UI primitives.
 *
 * Node's built-in type stripping handles `.ts` but not `.tsx`. The loader uses the already
 * installed Vite/Oxc transform from the loader thread, so the test suite needs no new dependency
 * and the production build keeps using the Steam JSX runtime unchanged.
 */

import { register } from 'node:module';

const loaderSource = `
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { transformWithOxc } from ${JSON.stringify(import.meta.resolve('vite'))};

export async function load(url, context, nextLoad) {
  if (url.endsWith(".tsx")) {
    const path = fileURLToPath(url);
    const source = await readFile(path, "utf8");
    const out = await transformWithOxc(source, path, { jsx: { runtime: "automatic" } });
    return { format: "module", source: out.code, shortCircuit: true };
  }
  return nextLoad(url, context);
}
`;

let loaderRegistered = false;

/** Registers the TSX transform hooks once for the current test process. */
export function registerTsxLoader(): void {
  if (loaderRegistered) return;
  loaderRegistered = true;
  const previous = process.noDeprecation;
  process.noDeprecation = true;
  try {
    const url = `data:text/javascript;base64,${Buffer.from(loaderSource).toString('base64')}`;
    register(url, import.meta.url);
  } finally {
    process.noDeprecation = previous;
  }
}
