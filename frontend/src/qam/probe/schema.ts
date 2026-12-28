/**
 * Sanitized probe report.
 *
 * The probe runs in development only. It must never publish tokens, UI text, storage, function
 * sources or arbitrary objects from Steam. This module rebuilds an allowlisted report field by
 * field and enforces global limits before anything is written to disk.
 */

/** Schema version of the sanitized probe report accepted by the daemon. */
export const PROBE_SCHEMA_VERSION = 1;

const STRING_LIMIT = 200;
const ARRAY_LIMIT = 200;
const OBJECT_LIMIT = 200;
const OUTPUT_LIMIT = 256 * 1024;

const GLOBAL_NAMES = new Set([
  'webpackChunksteamui',
  'SP_REACT',
  'SP_REACTDOM',
  'SP_JSX',
  'SteamClient',
  'SteamUIStore',
  'DeckyPluginLoader',
  'DeckyBackend',
  'g_PopupManager',
  '__zerodeckOwner',
]);

const SHARED_CONTEXT_TITLES = new Set([
  'SharedJSContext',
  'Steam Shared Context presented by Valve™',
  'Steam',
  'SP',
]);

/** Classification of one observed CEF target by title and loopback URL. */
export type ProbeTargetKind = 'gamepadui' | 'quick_access' | 'main_menu' | 'big_picture' | 'other';

/** Whether probing only observed the page (`passive`) or exercised it (`active`). */
export type ProbeMode = 'passive' | 'active';

/** Sanitized CEF target; query/hash are stripped and only loopback WebSocket URLs are kept. */
export interface ProbeTarget {
  title: string;
  url: string;
  kind: ProbeTargetKind;
  websocket?: string;
}

/** Metadata for one script observed on the page; no source text is ever exported. */
export interface ProbeScript {
  src?: string;
  type?: string;
  evaluated: 'requested' | 'unknown';
}

/** Bounded structural facts about the QAM DOM; text content is never included. */
export interface ProbeQam {
  document?: string;
  title?: string;
  classes: string[];
  ids: string[];
  tabs: { keys: string[] };
  width?: number;
  height?: number;
}

/** Bounded React root and fiber facts without component sources or rendered text. */
export interface ProbeReact {
  roots: Array<{ container?: string }>;
  fibers: Array<{ type?: string; displayName?: string; propKeys: string[] }>;
}

/** One candidate Steam module export with its descriptor shape and discovery evidence. */
export interface ProbeModuleCandidate {
  exportName?: string;
  moduleId?: string;
  displayName?: string;
  descriptor: {
    writable: boolean;
    configurable: boolean;
    enumerable: boolean;
    hasGetter: boolean;
    hasSetter: boolean;
  };
  evidence: string[];
  confidence: 'high' | 'low';
}

/** Bounded summary of the module registry and its candidate exports. */
export interface ProbeModules {
  registry?: string;
  count?: number;
  candidates: ProbeModuleCandidate[];
}

/** Sanitized allowlisted probe report; oversized fields are truncated before export. */
export interface ProbeReport {
  schema: typeof PROBE_SCHEMA_VERSION;
  mode: ProbeMode;
  synthetic: boolean;
  steam: {
    build?: string;
    channel?: string;
    react?: string;
    client_version?: string;
  };
  targets: ProbeTarget[];
  globals: Record<string, boolean>;
  scripts: ProbeScript[];
  qam: ProbeQam;
  react: ProbeReact;
  modules: ProbeModules;
  redactions: string[];
  truncated: boolean;
}

function record(value: unknown): Record<string, unknown> | undefined {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return undefined;
  return value as Record<string, unknown>;
}

function boundedString(value: unknown): string | undefined {
  if (typeof value !== 'string') return undefined;
  return value.slice(0, STRING_LIMIT);
}

function finiteNumber(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined;
}

function safeUrl(value: unknown): string | undefined {
  const raw = boundedString(value);
  if (raw === undefined) return undefined;
  try {
    const url = new URL(raw);
    url.search = '';
    url.hash = '';
    return `${url.origin}${url.pathname}`;
  } catch {
    return raw;
  }
}

function isLoopbackWs(value: unknown): boolean {
  const raw = boundedString(value);
  if (raw === undefined) return false;
  try {
    const url = new URL(raw);
    return (
      url.protocol === 'ws:' &&
      (url.hostname === '127.0.0.1' ||
        url.hostname === 'localhost' ||
        url.hostname === '[::1]' ||
        url.hostname === '::1')
    );
  } catch {
    return false;
  }
}

function isSteamLoopback(url: string): boolean {
  return url.startsWith('https://steamloopback.host/');
}

/** Classifies one CDP target without trusting its creation URL. */
export function classifyTarget(tab: { title: string; url: string }): ProbeTargetKind {
  const title = tab.title.trim();
  if (title.startsWith('QuickAccess_uid') || title === 'Quick Access') return 'quick_access';
  if (title.startsWith('MainMenu_uid') || title === 'Main Menu') return 'main_menu';
  if (title === 'Steam Big Picture Mode' || title === 'Big Picture') return 'big_picture';
  if (SHARED_CONTEXT_TITLES.has(title) && isSteamLoopback(tab.url)) return 'gamepadui';
  return 'other';
}

interface Limits {
  truncated: boolean;
}

function takeArray<T>(input: unknown, map: (value: unknown) => T | undefined, limits: Limits): T[] {
  if (!Array.isArray(input)) return [];
  if (input.length > ARRAY_LIMIT) limits.truncated = true;
  const output: T[] = [];
  for (const value of input.slice(0, ARRAY_LIMIT)) {
    const mapped = map(value);
    if (mapped !== undefined) output.push(mapped);
  }
  return output;
}

function takeStrings(input: unknown, limits: Limits): string[] {
  return takeArray(input, (value) => boundedString(value), limits);
}

function sanitizeTarget(value: unknown): ProbeTarget | undefined {
  const tab = record(value);
  if (!tab) return undefined;
  const title = boundedString(tab.title) ?? '';
  const url = safeUrl(tab.url) ?? '';
  const target: ProbeTarget = { title, url, kind: classifyTarget({ title, url }) };
  if (isLoopbackWs(tab.websocket)) target.websocket = safeUrl(tab.websocket);
  return target;
}

function sanitizeGlobals(value: unknown, limits: Limits): Record<string, boolean> {
  const input = record(value);
  if (!input) return {};
  const output: Record<string, boolean> = {};
  let keys = 0;
  for (const name of GLOBAL_NAMES) {
    if (keys >= OBJECT_LIMIT) {
      limits.truncated = true;
      break;
    }
    if (typeof input[name] === 'boolean') {
      output[name] = input[name];
      keys += 1;
    }
  }
  return output;
}

function sanitizeScripts(value: unknown, limits: Limits): ProbeScript[] {
  return takeArray(
    value,
    (item) => {
      const script = record(item);
      if (!script) return undefined;
      const result: ProbeScript = {
        evaluated: script.evaluated === 'requested' ? 'requested' : 'unknown',
      };
      const src = safeUrl(script.src);
      if (src !== undefined) result.src = src;
      const type = boundedString(script.type);
      if (type !== undefined) result.type = type;
      return result;
    },
    limits,
  );
}

function sanitizeQam(value: unknown, limits: Limits): ProbeQam {
  const input = record(value) ?? {};
  const tabs = record(input.tabs) ?? {};
  const qam: ProbeQam = {
    classes: takeStrings(input.classes, limits),
    ids: takeStrings(input.ids, limits),
    tabs: { keys: takeStrings(tabs.keys, limits) },
  };
  const document = boundedString(input.document);
  if (document !== undefined) qam.document = document;
  const title = boundedString(input.title);
  if (title !== undefined) qam.title = title;
  const width = finiteNumber(input.width);
  if (width !== undefined) qam.width = width;
  const height = finiteNumber(input.height);
  if (height !== undefined) qam.height = height;
  return qam;
}

function sanitizeReact(value: unknown, limits: Limits): ProbeReact {
  const input = record(value) ?? {};
  const roots = takeArray(
    input.roots,
    (item) => {
      const root = record(item);
      if (!root) return undefined;
      const container = boundedString(root.container);
      return container === undefined ? {} : { container };
    },
    limits,
  );
  const fibers = takeArray(
    input.fibers,
    (item) => {
      const fiber = record(item);
      if (!fiber) return undefined;
      const result: ProbeReact['fibers'][number] = {
        propKeys: takeStrings(fiber.propKeys, limits),
      };
      const type = boundedString(fiber.type);
      if (type !== undefined) result.type = type;
      const displayName = boundedString(fiber.displayName);
      if (displayName !== undefined) result.displayName = displayName;
      return result;
    },
    limits,
  );
  return { roots, fibers };
}

function sanitizeModules(value: unknown, limits: Limits): ProbeModules {
  const input = record(value) ?? {};
  const modules: ProbeModules = {
    candidates: takeArray(
      input.candidates,
      (item) => {
        const candidate = record(item);
        if (!candidate) return undefined;
        const descriptor = record(candidate.descriptor) ?? {};
        const result: ProbeModuleCandidate = {
          descriptor: {
            writable: descriptor.writable === true,
            configurable: descriptor.configurable === true,
            enumerable: descriptor.enumerable === true,
            hasGetter: descriptor.hasGetter === true,
            hasSetter: descriptor.hasSetter === true,
          },
          evidence: takeStrings(candidate.evidence, limits),
          confidence: candidate.confidence === 'high' ? 'high' : 'low',
        };
        const exportName = boundedString(candidate.exportName);
        if (exportName !== undefined) result.exportName = exportName;
        const moduleId = boundedString(candidate.moduleId);
        if (moduleId !== undefined) result.moduleId = moduleId;
        const displayName = boundedString(candidate.displayName);
        if (displayName !== undefined) result.displayName = displayName;
        return result;
      },
      limits,
    ),
  };
  const registry = boundedString(input.registry);
  if (registry !== undefined) modules.registry = registry;
  const count = finiteNumber(input.count);
  if (count !== undefined) modules.count = count;
  return modules;
}

function sanitizeSteam(value: unknown): ProbeReport['steam'] {
  const input = record(value) ?? {};
  const steam: ProbeReport['steam'] = {};
  const build = boundedString(input.build);
  if (build !== undefined) steam.build = build;
  const channel = boundedString(input.channel);
  if (channel !== undefined) steam.channel = channel;
  const react = boundedString(input.react);
  if (react !== undefined) steam.react = react;
  const clientVersion = boundedString(input.client_version);
  if (clientVersion !== undefined) steam.client_version = clientVersion;
  return steam;
}

/** Rebuilds a probe report from the allowlisted fields only. */
export function sanitizeProbeReport(input: unknown): ProbeReport {
  const report = record(input);
  if (!report) throw new Error('probe report must be an object');
  if (report.schema !== PROBE_SCHEMA_VERSION) {
    throw new Error(`unsupported probe schema: ${String(report.schema)}`);
  }

  const limits: Limits = { truncated: report.truncated === true };
  const result: ProbeReport = {
    schema: PROBE_SCHEMA_VERSION,
    mode: report.mode === 'active' ? 'active' : 'passive',
    synthetic: report.synthetic === true,
    steam: sanitizeSteam(report.steam),
    targets: takeArray(report.targets, sanitizeTarget, limits),
    globals: sanitizeGlobals(report.globals, limits),
    scripts: sanitizeScripts(report.scripts, limits),
    qam: sanitizeQam(report.qam, limits),
    react: sanitizeReact(report.react, limits),
    modules: sanitizeModules(report.modules, limits),
    redactions: takeStrings(report.redactions, limits),
    truncated: limits.truncated,
  };

  if (JSON.stringify(result).length > OUTPUT_LIMIT) {
    result.targets = result.targets.slice(0, 20);
    result.scripts = result.scripts.slice(0, 20);
    result.react.fibers = result.react.fibers.slice(0, 20);
    result.modules.candidates = result.modules.candidates.slice(0, 20);
    result.truncated = true;
  }
  if (JSON.stringify(result).length > OUTPUT_LIMIT) {
    result.targets = [];
    result.scripts = [];
    result.react = { roots: [], fibers: [] };
    result.modules = { candidates: [] };
    result.qam = { classes: [], ids: [], tabs: { keys: [] } };
    result.redactions = [];
    result.truncated = true;
  }
  return result;
}
