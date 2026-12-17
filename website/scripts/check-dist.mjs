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

function isSkippedUrl(value) {
  return /^(?:[a-z][a-z0-9+.-]*:|\/\/|#)/i.test(value);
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

function resolvesInDist(distDir, pathname) {
  const withoutQuery = pathname.split(/[?#]/, 1)[0];
  const decoded = decodePathname(withoutQuery);
  if (!decoded.startsWith(SITE_BASE)) return false;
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
    if (hasFile(candidate)) return true;
  }
  return false;
}

function attributesOf(tag) {
  const attributes = [];
  const pattern = /(?:^|\s)(href|src)\s*=\s*(?:"([^"]*)"|'([^']*)')/gi;
  let match = pattern.exec(tag);
  while (match) {
    attributes.push(match[2] ?? match[3] ?? '');
    match = pattern.exec(tag);
  }
  return attributes;
}

export function collectDistIssues(distDir = defaultDistDir) {
  const issues = [];
  const htmlFiles = walkHtml(distDir);
  if (htmlFiles.length === 0) {
    issues.push(`No exported HTML files found in ${distDir}`);
    return issues;
  }

  for (const file of htmlFiles) {
    const html = readFileSync(file, 'utf8');
    const relativeFile = path.relative(distDir, file).split(path.sep).join('/');
    const tags = html.match(/<[a-z][^>]*>/gi) ?? [];
    for (const tag of tags) {
      for (const rawValue of attributesOf(tag)) {
        const value = rawValue.trim().replaceAll('&amp;', '&');
        if (!value || isSkippedUrl(value)) continue;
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
        if (!resolvesInDist(distDir, value)) {
          issues.push(`${relativeFile}: internal reference "${value}" does not resolve in dist`);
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
