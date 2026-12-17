const DEFAULT_BASE = '/zerodeck';

function readBaseUrl(): string {
  const env = import.meta.env as { BASE_URL?: string } | undefined;
  return env?.BASE_URL ?? `${DEFAULT_BASE}/`;
}

export function normalizeBase(value: string): string {
  const trimmed = value.replace(/\/+$/, '');
  if (!trimmed || trimmed === '/') return '';
  return trimmed.startsWith('/') ? trimmed : `/${trimmed}`;
}

export const BASE_PATH = normalizeBase(readBaseUrl());
export const DOCS_BASE_URL = `${BASE_PATH}/docs`;

export function withBase(pathname: string): string {
  const normalized = pathname.startsWith('/') ? pathname : `/${pathname}`;
  if (!BASE_PATH) return normalized;
  if (normalized === BASE_PATH || normalized.startsWith(`${BASE_PATH}/`)) return normalized;
  return `${BASE_PATH}${normalized}`;
}

export function docsRoute(slug: string, base = BASE_PATH): string {
  const clean = slug.replace(/^\/+|\/+$/g, '');
  const docsBase = `${base}/docs`;
  return clean ? `${docsBase}/${clean}/` : `${docsBase}/`;
}

export function markdownRoute(slug: string, base = BASE_PATH): string {
  const clean = slug.replace(/^\/+|\/+$/g, '');
  const docsBase = `${base}/docs`;
  return clean ? `${docsBase}/${clean}.md` : `${base}/docs.md`;
}
