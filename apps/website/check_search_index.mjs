// Offline probe for the built Blood website and its Pagefind index.
//
// Usage: node apps/website/check_search_index.mjs [--dir website/dist-blood]
// Starts the static server on an ephemeral loopback port, then checks over HTTP that:
//   - the search dialog markup and hashed lazy script asset are served,
//   - pagefind/pagefind.js, pagefind/pagefind-entry.json, and the index/fragment/wasm files
//     referenced by the index exist and are non-empty,
//   - the landing page is not indexed (data-pagefind-ignore) and docs articles carry
//     data-pagefind-body.
// Deterministic and fully offline: no browser or network access is required.
import { existsSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { createStaticServer } from './serve_dist.mjs';

function parseArgs(argv) {
  let root = path.resolve(import.meta.dirname, '../../website/dist-blood');
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--dir' && argv[i + 1]) root = path.resolve(argv[++i]);
    else throw new Error(`unknown argument: ${argv[i]}`);
  }
  return { root };
}

function firstFile(dir, prefix, suffix) {
  if (!existsSync(dir)) return null;
  const name = readdirSync(dir)
    .filter((entry) => entry.startsWith(prefix) && entry.endsWith(suffix))
    .sort()[0];
  return name ?? null;
}

async function get(baseUrl, pathname) {
  const response = await fetch(`${baseUrl}${pathname}`);
  const bytes = new Uint8Array(await response.arrayBuffer());
  return { response, bytes };
}

async function main() {
  const { root } = parseArgs(process.argv.slice(2));
  if (!existsSync(path.join(root, 'index.html'))) {
    throw new Error(`missing build at ${root}; run just website-blood-build first`);
  }
  if (!existsSync(path.join(root, 'pagefind/pagefind.js'))) {
    throw new Error(`missing Pagefind index at ${root}/pagefind; run just _website-blood-search first`);
  }

  const server = createStaticServer({ root });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address();
  const baseUrl = `http://127.0.0.1:${port}`;
  try {
    const landing = await get(baseUrl, '/zerodeck/');
    if (landing.response.status !== 200) throw new Error(`landing returned ${landing.response.status}`);
    const landingHtml = new TextDecoder().decode(landing.bytes);
    if (!landingHtml.includes('data-zd-search-dialog')) throw new Error('landing has no search dialog');
    if (!landingHtml.includes('data-pagefind-ignore')) throw new Error('landing is not marked data-pagefind-ignore');
    const scriptMatch = landingHtml.match(/data-zd-search-script="([^"]+)"/);
    if (!scriptMatch) throw new Error('landing has no hashed search script reference');
    const scriptPath = scriptMatch[1];
    if (!/^\/zerodeck\/assets\/search\.[0-9a-f]{12}\.js$/.test(scriptPath)) {
      throw new Error(`unexpected search script path: ${scriptPath}`);
    }
    const script = await get(baseUrl, scriptPath);
    if (script.response.status !== 200 || script.bytes.length === 0) {
      throw new Error(`search script ${scriptPath} returned ${script.response.status}`);
    }
    const scriptText = new TextDecoder().decode(script.bytes);
    for (const needle of ['/zerodeck/pagefind/pagefind.js', '/zerodeck/pagefind/', '/zerodeck/']) {
      if (!scriptText.includes(needle)) throw new Error(`search script is missing ${needle}`);
    }

    const docs = await get(baseUrl, '/zerodeck/docs/');
    if (docs.response.status !== 200) throw new Error(`docs returned ${docs.response.status}`);
    if (!new TextDecoder().decode(docs.bytes).includes('data-pagefind-body')) {
      throw new Error('docs article is missing data-pagefind-body');
    }

    const pagefindJs = await get(baseUrl, '/zerodeck/pagefind/pagefind.js');
    if (pagefindJs.response.status !== 200 || pagefindJs.bytes.length === 0) {
      throw new Error(`pagefind.js returned ${pagefindJs.response.status}`);
    }
    if (!pagefindJs.response.headers.get('content-type')?.includes('javascript')) {
      throw new Error('pagefind.js is not served as JavaScript');
    }
    const entry = await get(baseUrl, '/zerodeck/pagefind/pagefind-entry.json');
    if (entry.response.status !== 200) throw new Error(`pagefind-entry.json returned ${entry.response.status}`);
    const metadata = JSON.parse(new TextDecoder().decode(entry.bytes));
    const languages = Object.entries(metadata.languages ?? {});
    if (languages.length === 0) throw new Error('pagefind-entry.json lists no languages');
    let pages = 0;
    for (const [language, info] of languages) {
      pages += info.page_count ?? 0;
      const wasmPath = `/zerodeck/pagefind/wasm.${language}.pagefind`;
      const wasm = await get(baseUrl, wasmPath);
      if (wasm.response.status !== 200 || wasm.bytes.length === 0) {
        throw new Error(`${wasmPath} returned ${wasm.response.status}`);
      }
      if (info.hash) {
        const metaPath = `/zerodeck/pagefind/pagefind.${info.hash}.pf_meta`;
        const meta = await get(baseUrl, metaPath);
        if (meta.response.status !== 200 || meta.bytes.length === 0) {
          throw new Error(`${metaPath} returned ${meta.response.status}`);
        }
      }
    }
    if (pages === 0) throw new Error('Pagefind indexed zero pages');

    const indexFile = firstFile(path.join(root, 'pagefind/index'), '', '.pf_index');
    if (!indexFile) throw new Error('no Pagefind .pf_index file emitted');
    const indexProbe = await get(baseUrl, `/zerodeck/pagefind/index/${indexFile}`);
    if (indexProbe.response.status !== 200 || indexProbe.bytes.length === 0) {
      throw new Error(`index file ${indexFile} returned ${indexProbe.response.status}`);
    }
    const fragmentFile = firstFile(path.join(root, 'pagefind/fragment'), '', '.pf_fragment');
    if (!fragmentFile) throw new Error('no Pagefind .pf_fragment file emitted');
    const fragmentProbe = await get(baseUrl, `/zerodeck/pagefind/fragment/${fragmentFile}`);
    if (fragmentProbe.response.status !== 200 || fragmentProbe.bytes.length === 0) {
      throw new Error(`fragment file ${fragmentFile} returned ${fragmentProbe.response.status}`);
    }

    console.log(`search index ok: ${pages} pages indexed, ${scriptPath}, index/${indexFile}, fragment/${fragmentFile}`);
  } finally {
    await new Promise((resolve) => server.close(resolve));
  }
}

main().catch((error) => {
  console.error(`check_search_index: ${error.message}`);
  process.exit(1);
});
