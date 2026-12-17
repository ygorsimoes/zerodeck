import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
export const defaultDistDir = path.resolve(scriptDir, '../dist');
export const SITE_BASE = '/zerodeck';

function walkHtml(directory) {
  const files = [];
  if (!existsSync(directory)) return files;
  const entries = readdirSync(directory, { withFileTypes: true }).sort((a, b) =>
    a.name.localeCompare(b.name),
  );
  for (const entry of entries) {
    const absolute = path.join(directory, entry.name);
    if (entry.isDirectory()) files.push(...walkHtml(absolute));
    else if (entry.name.endsWith('.html')) files.push(absolute);
  }
  return files;
}

function isExternalUrl(value) {
  return /^(?:[a-z][a-z0-9+.-]*:|\/\/)/i.test(value);
}

function decodeHtmlEntities(value) {
  return value.replace(/&(#x[0-9a-f]+|#\d+|amp|lt|gt|quot|apos);/gi, (entity, code) => {
    const named = {
      amp: '&',
      lt: '<',
      gt: '>',
      quot: '"',
      apos: "'",
    };
    const namedValue = named[code.toLowerCase()];
    if (namedValue !== undefined) return namedValue;
    const radix = code[1]?.toLowerCase() === 'x' ? 16 : 10;
    const digits = radix === 16 ? code.slice(2) : code.slice(1);
    const codePoint = Number.parseInt(digits, radix);
    if (
      !Number.isInteger(codePoint) ||
      codePoint < 0 ||
      codePoint > 0x10ffff ||
      (codePoint >= 0xd800 && codePoint <= 0xdfff)
    ) {
      return entity;
    }
    return String.fromCodePoint(codePoint);
  });
}

function decodePathname(value) {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

function hasFile(candidate) {
  try {
    return statSync(candidate).isFile();
  } catch {
    return false;
  }
}

function resolveInDist(distDir, pathname) {
  const withoutQuery = pathname.split(/[?#]/, 1)[0];
  const decoded = decodePathname(withoutQuery);
  if (!decoded.startsWith(SITE_BASE)) return null;
  const relative = decoded.slice(SITE_BASE.length).replace(/^\/+/, '');
  const resolvedDist = path.resolve(distDir);
  const candidates = relative
    ? [
        path.resolve(resolvedDist, relative),
        path.resolve(resolvedDist, relative, 'index.html'),
        path.resolve(resolvedDist, `${relative}.html`),
      ]
    : [path.join(resolvedDist, 'index.html')];

  for (const candidate of candidates) {
    if (!candidate.startsWith(resolvedDist + path.sep) && candidate !== resolvedDist) continue;
    if (hasFile(candidate)) return candidate;
  }
  return null;
}

function attributesOf(tag) {
  const attributes = [];
  const pattern = /(?:^|\s)(href|src)\s*=\s*(?:"([^"]*)"|'([^']*)')/gi;
  let match = pattern.exec(tag);
  while (match) {
    attributes.push({ name: match[1].toLowerCase(), value: match[2] ?? match[3] ?? '' });
    match = pattern.exec(tag);
  }
  return attributes;
}

function idsOf(tags) {
  const ids = new Set();
  const pattern = /(?:^|\s)id\s*=\s*(?:"([^"]*)"|'([^']*)')/gi;
  for (const tag of tags) {
    pattern.lastIndex = 0;
    let match = pattern.exec(tag);
    while (match) {
      ids.add(decodeHtmlEntities(match[1] ?? match[2] ?? ''));
      match = pattern.exec(tag);
    }
  }
  return ids;
}

function fragmentOf(value) {
  const hashIndex = value.indexOf('#');
  if (hashIndex === -1) return null;
  const raw = value.slice(hashIndex + 1);
  if (!raw) return null;
  return decodePathname(raw);
}

export function collectDistIssues(distDir = defaultDistDir) {
  const issues = [];
  const htmlFiles = walkHtml(distDir);
  if (htmlFiles.length === 0) {
    issues.push(`No exported HTML files found in ${distDir}`);
    return issues;
  }

  const documents = new Map();
  const loadDocument = (file) => {
    let document = documents.get(file);
    if (!document) {
      const html = readFileSync(file, 'utf8');
      const tags = html.match(/<[a-z][^>]*>/gi) ?? [];
      document = { tags, ids: idsOf(tags) };
      documents.set(file, document);
    }
    return document;
  };

  for (const file of htmlFiles) {
    const document = loadDocument(file);
    const relativeFile = path.relative(distDir, file).split(path.sep).join('/');
    for (const tag of document.tags) {
      for (const attribute of attributesOf(tag)) {
        const value = decodeHtmlEntities(attribute.value.trim());
        if (!value || isExternalUrl(value)) continue;

        if (value.startsWith('#')) {
          if (attribute.name !== 'href') continue;
          const fragment = fragmentOf(value);
          if (fragment !== null && !document.ids.has(fragment)) {
            issues.push(
              `${relativeFile}: same-page fragment "${value}" does not match an id in ${relativeFile}`,
            );
          }
          continue;
        }

        if (!value.startsWith('/')) {
          issues.push(`${relativeFile}: internal reference "${value}" is not root-relative`);
          continue;
        }
        if (value !== SITE_BASE && !value.startsWith(`${SITE_BASE}/`)) {
          issues.push(
            `${relativeFile}: internal reference "${value}" is missing the ${SITE_BASE} prefix`,
          );
          continue;
        }
        const targetFile = resolveInDist(distDir, value);
        if (!targetFile) {
          issues.push(`${relativeFile}: internal reference "${value}" does not resolve in dist`);
          continue;
        }
        if (attribute.name !== 'href' || !targetFile.endsWith('.html')) continue;
        const fragment = fragmentOf(value);
        if (fragment === null) continue;
        const targetRelative = path.relative(distDir, targetFile).split(path.sep).join('/');
        if (!loadDocument(targetFile).ids.has(fragment)) {
          issues.push(
            `${relativeFile}: cross-page fragment "${value}" does not match an id in ${targetRelative}`,
          );
        }
      }
    }
  }
  return issues;
}

const invokedPath = process.argv[1] ? path.resolve(process.argv[1]) : '';
if (invokedPath === fileURLToPath(import.meta.url)) {
  const distDir = process.argv[2] ? path.resolve(process.argv[2]) : defaultDistDir;
  const issues = collectDistIssues(distDir);
  if (issues.length > 0) {
    console.error(`[website] found ${issues.length} broken internal reference(s):`);
    for (const issue of issues) console.error(`- ${issue}`);
    process.exitCode = 1;
  } else {
    console.log(
      `[website] checked exported HTML links and assets in ${path.relative(process.cwd(), distDir)}`,
    );
  }
}
