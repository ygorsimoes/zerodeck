/**
 * Development-only CDP probe for Steam's CEF targets.
 *
 * This script is not part of the frontend bundle or the release archive. It only talks to a
 * loopback debugger, only issues `Runtime.evaluate`, and sanitizes every page response before it
 * leaves the process.
 */

import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

import {
  classifyTarget,
  PROBE_SCHEMA_VERSION,
  type ProbeReport,
  type ProbeTarget,
  sanitizeProbeReport,
} from '../src/qam/probe/schema.ts';

export interface ProbeSocket {
  readonly sent?: string[];
  onmessage: ((event: { data: unknown }) => void) | null;
  onerror: ((event: unknown) => void) | null;
  send(data: string): void;
  close(): void;
}

export interface ProbeOptions {
  host: string;
  port: number;
  mode: 'passive' | 'active';
  fetch?: typeof fetch;
  connect?: (url: string) => ProbeSocket;
  timeoutMs?: number;
}

export interface CdpRequest {
  id: number;
  method: 'Runtime.evaluate';
  params: {
    expression: string;
    returnByValue: true;
    awaitPromise: true;
  };
}

interface RawTarget {
  title: string;
  url: string;
  kind: ProbeTarget['kind'];
  websocket?: string;
}

const DEFAULT_TIMEOUT_MS = 5_000;
const ALLOWED_KINDS = new Set<ProbeTarget['kind']>(['gamepadui', 'quick_access', 'main_menu']);

/** Builds the only CDP command this probe is allowed to send. */
export function buildCdpRequest(expression: string): CdpRequest {
  return {
    id: 1,
    method: 'Runtime.evaluate',
    params: {
      expression,
      returnByValue: true,
      awaitPromise: true,
    },
  };
}

function isLoopbackHost(host: string): boolean {
  return host === '127.0.0.1' || host === 'localhost' || host === '::1' || host === '[::1]';
}

function isLoopbackWs(value: string): boolean {
  try {
    const url = new URL(value);
    return (
      url.protocol === 'ws:' &&
      (url.hostname === '127.0.0.1' ||
        url.hostname === 'localhost' ||
        url.hostname === '::1' ||
        url.hostname === '[::1]')
    );
  } catch {
    return false;
  }
}

function httpBase(host: string, port: number): string {
  const rendered = host.includes(':') && !host.startsWith('[') ? `[${host}]` : host;
  return `http://${rendered}:${port}`;
}

function parseTargets(raw: unknown): RawTarget[] {
  if (!Array.isArray(raw)) throw new Error('CEF /json did not return an array');
  const targets: RawTarget[] = [];
  for (const value of raw) {
    if (value === null || typeof value !== 'object') continue;
    const tab = value as Record<string, unknown>;
    if (typeof tab.title !== 'string' || typeof tab.url !== 'string') continue;
    const kind = classifyTarget({ title: tab.title, url: tab.url });
    if (!ALLOWED_KINDS.has(kind)) continue;
    const target: RawTarget = { title: tab.title, url: tab.url, kind };
    if (typeof tab.webSocketDebuggerUrl === 'string') {
      target.websocket = tab.webSocketDebuggerUrl;
    }
    targets.push(target);
  }
  return targets;
}

function readScript(name: 'passive.js' | 'active.js'): string {
  return readFileSync(new URL(`./probe/${name}`, import.meta.url), 'utf8');
}

function defaultConnect(url: string): ProbeSocket {
  const ctor = (globalThis as { WebSocket?: new (url: string) => WebSocketLike }).WebSocket;
  if (!ctor) throw new Error('this Node runtime does not provide WebSocket');
  const ws = new ctor(url);
  const socket: ProbeSocket = {
    onmessage: null,
    onerror: null,
    send: (data) => ws.send(data),
    close: () => ws.close(),
  };
  ws.onmessage = (event: { data: unknown }) => socket.onmessage?.(event);
  ws.onerror = (event: unknown) => socket.onerror?.(event);
  return socket;
}

interface WebSocketLike {
  onmessage: ((event: { data: unknown }) => void) | null;
  onerror: ((event: unknown) => void) | null;
  send(data: string): void;
  close(): void;
}

function evaluate(socket: ProbeSocket, expression: string, timeoutMs: number): Promise<unknown> {
  const request = buildCdpRequest(expression);
  return new Promise((resolvePromise, reject) => {
    const timer = setTimeout(() => {
      reject(new Error('CDP evaluation timed out'));
    }, timeoutMs);
    const finish = (action: () => void) => {
      clearTimeout(timer);
      action();
    };
    socket.onmessage = (event) => {
      let message: {
        id?: unknown;
        error?: unknown;
        result?: { result?: { value?: unknown } };
      };
      try {
        message = JSON.parse(String(event.data)) as typeof message;
      } catch {
        return;
      }
      if (message.id !== request.id) return;
      finish(() => {
        if (message.error !== undefined) {
          reject(new Error(`CDP error: ${JSON.stringify(message.error)}`));
          return;
        }
        resolvePromise(message.result?.result?.value);
      });
    };
    socket.onerror = (event) => {
      finish(() => reject(new Error(`CDP socket error: ${String(event)}`)));
    };
    socket.send(JSON.stringify(request));
  });
}

function pageReport(value: unknown): Record<string, unknown> {
  if (value === null || typeof value !== 'object' || Array.isArray(value)) return {};
  return value as Record<string, unknown>;
}

/** Runs one probe against the loopback debugger and returns a sanitized report. */
export async function runProbe(options: ProbeOptions): Promise<ProbeReport> {
  if (!isLoopbackHost(options.host)) {
    throw new Error('probe host must be loopback');
  }
  if (!Number.isInteger(options.port) || options.port < 1 || options.port > 65_535) {
    throw new Error('probe port must be an integer between 1 and 65535');
  }
  const doFetch = options.fetch ?? fetch;
  const response = await doFetch(`${httpBase(options.host, options.port)}/json`);
  if (!response.ok) throw new Error(`CEF /json returned HTTP ${response.status}`);
  const targets = parseTargets(await response.json());

  const pages: Record<string, Record<string, unknown>> = {};
  for (const target of targets) {
    if (!target.websocket || !isLoopbackWs(target.websocket)) continue;
    const socket = (options.connect ?? defaultConnect)(target.websocket);
    try {
      const script = readScript(options.mode === 'active' ? 'active.js' : 'passive.js');
      const value = await evaluate(socket, script, options.timeoutMs ?? DEFAULT_TIMEOUT_MS);
      pages[target.kind] = pageReport(value);
    } catch (err: unknown) {
      console.warn(
        `[qam-probe] ${target.title}: ${err instanceof Error ? err.message : String(err)}`,
      );
    } finally {
      socket.close();
    }
  }

  const page = pages.gamepadui ?? pages.quick_access ?? pages.main_menu ?? {};
  return sanitizeProbeReport({
    schema: PROBE_SCHEMA_VERSION,
    mode: options.mode,
    synthetic: false,
    steam: page.steam,
    targets,
    globals: page.globals,
    scripts: page.scripts,
    qam: page.qam,
    react: page.react,
    modules: page.modules,
  });
}

function parseArgs(argv: string[]): { options: ProbeOptions; out?: string } {
  const options: ProbeOptions = {
    host: '127.0.0.1',
    port: 8080,
    mode: 'passive',
  };
  let out: string | undefined;
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    const value = argv[index + 1];
    switch (arg) {
      case '--host':
        if (!value) throw new Error('--host requires a value');
        options.host = value;
        index += 1;
        break;
      case '--port':
        if (!value) throw new Error('--port requires a value');
        options.port = Number(value);
        index += 1;
        break;
      case '--mode':
        if (value !== 'passive' && value !== 'active') {
          throw new Error('--mode must be passive or active');
        }
        options.mode = value;
        index += 1;
        break;
      case '--out':
        if (!value) throw new Error('--out requires a path');
        out = value;
        index += 1;
        break;
      default:
        throw new Error(`unknown argument: ${arg}`);
    }
  }
  return { options, out };
}

async function main(): Promise<void> {
  const { options, out } = parseArgs(process.argv.slice(2));
  const report = await runProbe(options);
  const text = `${JSON.stringify(report, null, 2)}\n`;
  if (out) {
    writeFileSync(out, text, { mode: 0o600 });
  } else {
    process.stdout.write(text);
  }
}

const entry = process.argv[1];
if (entry && import.meta.url === pathToFileURL(resolve(entry)).href) {
  main().catch((err: unknown) => {
    console.error(`qam-probe: ${err instanceof Error ? err.message : String(err)}`);
    process.exitCode = 1;
  });
}
