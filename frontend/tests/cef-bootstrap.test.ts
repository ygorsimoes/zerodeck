import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'vite-plus/test';

const bundleSource = readFileSync(
  new URL('../../packages/runtime/steam_bundle/bundle.blood', import.meta.url),
  'utf8',
);
const sourceMatch = bundleSource.match(/pub const BOOTSTRAP_PAGE_JS: str = r#"([\s\S]*?)"#/);
assert.ok(sourceMatch, 'could not locate BOOTSTRAP_PAGE_JS in steam_bundle/bundle.blood');
const source = sourceMatch[1];

interface FakeScript {
  type: string;
  src: string;
  dataset: Record<string, string>;
  parentNode?: FakeDocumentElement;
}

class FakeDocumentElement {
  scripts: FakeScript[] = [];

  appendChild(script: FakeScript): void {
    script.parentNode = this;
    this.scripts.push(script);
  }

  removeChild(script: FakeScript): void {
    this.scripts = this.scripts.filter((entry) => entry !== script);
    script.parentNode = undefined;
  }
}

class FakeDocument {
  documentElement = new FakeDocumentElement();
  body = new FakeDocumentElement();

  createElement(): FakeScript {
    return { type: '', src: '', dataset: {} };
  }

  querySelectorAll(selector: string): FakeScript[] {
    assert.equal(selector, 'script[data-zerodeck-bootstrap]');
    return [...this.documentElement.scripts];
  }
}

class FakeCustomEvent {
  readonly type: string;
  readonly init?: unknown;

  constructor(type: string, init?: unknown) {
    this.type = type;
    this.init = init;
  }
}

function makePage(attempt: string, mode = 'auto') {
  const events: string[] = [];
  const page: {
    __zerodeckCef: { instance: string; context: string; attempt: string };
    __zerodeckFrontendBase: string;
    __zerodeckQamMode: string;
    __zerodeckBootstrap?: {
      status: string;
      attempt?: string;
      instance?: string;
      context?: string;
      mode?: string;
    };
    document: FakeDocument;
    events: string[];
    CustomEvent: typeof FakeCustomEvent;
    dispatchEvent(event: { type: string }): boolean;
  } = {
    __zerodeckCef: { instance: 'daemon-1', context: 'ctx-1', attempt },
    __zerodeckFrontendBase: 'http://127.0.0.1:1337/frontend/',
    __zerodeckQamMode: mode,
    document: new FakeDocument(),
    events,
    CustomEvent: FakeCustomEvent,
    dispatchEvent(event: { type: string }) {
      events.push(event.type);
      return true;
    },
  };
  const bootstrap = new Function('page', `${source}\nreturn zerodeckBootstrap;`)(page);
  return { page, bootstrap };
}

test('a first injection appends an attempt-tagged bootstrap module', () => {
  const { page, bootstrap } = makePage('attempt-1');
  bootstrap(page);

  const scripts = page.document.documentElement.scripts;
  assert.equal(scripts.length, 1);
  assert.equal(scripts[0]?.type, 'module');
  assert.match(scripts[0]?.src ?? '', /bootstrap\.js\?cef_instance=daemon-1/);
  assert.match(scripts[0]?.src ?? '', /cef_attempt=attempt-1/);
  assert.equal(page.__zerodeckBootstrap?.status, 'pending');
  assert.deepEqual(page.events, ['zerodeck:bootstrap-retry']);
});

test('a new attempt replaces the pending script when the first never executed', () => {
  const { page, bootstrap } = makePage('attempt-1');
  bootstrap(page);

  page.__zerodeckCef = { instance: 'daemon-1', context: 'ctx-1', attempt: 'attempt-2' };
  bootstrap(page);

  const scripts = page.document.documentElement.scripts;
  assert.equal(scripts.length, 1, 'stale pending scripts must be removed');
  assert.match(scripts[0]?.src ?? '', /cef_attempt=attempt-2/);
  assert.equal(page.__zerodeckBootstrap?.attempt, 'attempt-2');
});

test('an active mount is reused for the same context while adopting a new attempt', () => {
  const { page, bootstrap } = makePage('attempt-1');
  bootstrap(page);
  page.__zerodeckBootstrap = { ...page.__zerodeckBootstrap, status: 'active' };
  page.events.length = 0;

  page.__zerodeckCef = { instance: 'daemon-1', context: 'ctx-1', attempt: 'attempt-2' };
  bootstrap(page);

  assert.equal(page.document.documentElement.scripts.length, 1);
  assert.deepEqual(page.events, ['zerodeck:cef-attempt']);
  assert.equal(page.__zerodeckBootstrap.status, 'active');
  assert.equal(page.__zerodeckBootstrap.attempt, 'attempt-2');
  assert.equal(page.__zerodeckBootstrap.mode, 'auto');
});

test('an active mount from another context is replaced instead of reused', () => {
  const { page, bootstrap } = makePage('attempt-1');
  bootstrap(page);
  page.__zerodeckBootstrap = { ...page.__zerodeckBootstrap, status: 'active' };
  page.events.length = 0;

  page.__zerodeckCef = { instance: 'daemon-1', context: 'ctx-2', attempt: 'attempt-2' };
  bootstrap(page);

  assert.equal(page.document.documentElement.scripts.length, 1);
  assert.deepEqual(page.events, ['zerodeck:bootstrap-retry']);
  assert.match(page.document.documentElement.scripts[0]?.src ?? '', /cef_attempt=attempt-2/);
  assert.equal(page.__zerodeckBootstrap.status, 'pending');
  assert.equal(page.__zerodeckBootstrap.context, 'ctx-2');
});

test('an active mount from another daemon instance is replaced instead of reused', () => {
  const { page, bootstrap } = makePage('attempt-1');
  bootstrap(page);
  page.__zerodeckBootstrap = { ...page.__zerodeckBootstrap, status: 'active' };
  page.events.length = 0;

  page.__zerodeckCef = { instance: 'daemon-2', context: 'ctx-1', attempt: 'attempt-2' };
  bootstrap(page);

  assert.equal(page.document.documentElement.scripts.length, 1);
  assert.deepEqual(page.events, ['zerodeck:bootstrap-retry']);
  assert.match(page.document.documentElement.scripts[0]?.src ?? '', /cef_instance=daemon-2/);
  assert.equal(page.__zerodeckBootstrap.status, 'pending');
  assert.equal(page.__zerodeckBootstrap.instance, 'daemon-2');
});

test('an active mount with a changed QAM mode is replaced instead of reused', () => {
  const { page, bootstrap } = makePage('attempt-1', 'auto');
  bootstrap(page);
  page.__zerodeckBootstrap = { ...page.__zerodeckBootstrap, status: 'active' };
  page.events.length = 0;

  page.__zerodeckQamMode = 'off';
  page.__zerodeckCef = { instance: 'daemon-1', context: 'ctx-1', attempt: 'attempt-2' };
  bootstrap(page);

  assert.equal(page.document.documentElement.scripts.length, 1);
  assert.deepEqual(page.events, ['zerodeck:bootstrap-retry']);
  assert.equal(page.__zerodeckBootstrap.status, 'pending');
  assert.equal(page.__zerodeckBootstrap.mode, 'off');
});
